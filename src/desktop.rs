use crate::{
    Result,
    campaign::{self, Campaign, now},
    open,
    preview::{self, Source, Update},
    scheduler::{self, Player, Schedule},
};
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use webview2_com::{
    CoTaskMemPWSTR, Microsoft::Web::WebView2::Win32::*, WebMessageReceivedEventHandler,
};
use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::{HSTRING, Interface, PWSTR},
};

enum Event {
    Click(Value),
    Klei(i64, Result<Option<Campaign>>),
    Account(Option<Value>),
    Preview(Update),
}

fn account() -> Option<Value> {
    let out = Command::new(env::current_exe().ok()?)
        .arg("progress")
        .env("DST_DROPS_GUI", "1")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

const NO_PROGRESS: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
struct ProgressWatch {
    baseline: Option<u64>,
    deadline: Option<Instant>,
    last_report: Option<Instant>,
    searching: Option<Receiver<Option<u64>>>,
    waiting: bool,
}

impl ProgressWatch {
    fn observe(&mut self, at: Instant, playing: bool, seconds: Option<u64>) {
        if !playing || seconds.is_none() {
            *self = Self::default();
            return;
        }
        // 休眠期间没有播放器报告，不能把这段时间计入连续挂机。
        if self.baseline != seconds
            || self
                .last_report
                .is_none_or(|last| at.duration_since(last) > Duration::from_secs(10))
        {
            *self = Self {
                baseline: seconds,
                deadline: Some(at + NO_PROGRESS),
                ..Self::default()
            };
        }
        self.last_report = Some(at);
    }

    fn due(&self, at: Instant) -> bool {
        self.searching.is_none() && self.deadline.is_some_and(|deadline| at >= deadline)
    }

    fn replacement(&mut self, at: Instant) -> Option<u64> {
        let result = self.searching.as_ref()?.try_recv().ok()?;
        self.searching = None;
        if result.is_none() {
            self.waiting = true;
            self.deadline = Some(at + Duration::from_secs(300));
        }
        result
    }
}

fn other_rooms(mut ids: Vec<String>, current: u64) -> Vec<String> {
    let current = current.to_string();
    if let Some(i) = ids.iter().position(|id| id == &current) {
        ids.rotate_left(i + 1);
        ids.retain(|id| id != &current);
    }
    ids
}

struct Playback {
    child: Player,
    reports: Receiver<Value>,
    latest: Value,
    watch: ProgressWatch,
}

impl Playback {
    fn start(ids: &[String], compat: bool) -> Result<Self> {
        let mut child = Player::start(ids, true, compat)?;
        let output = child.0.stdout.take().ok_or("无法读取播放器状态")?;
        let (tx, reports) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(value) = serde_json::from_str::<Value>(&line)
                    && value["room"].is_u64()
                    && tx.send(value).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            reports,
            latest: Value::Null,
            watch: ProgressWatch::default(),
        })
    }
}

enum ListUpdate {
    Rooms(Result<Vec<Value>>),
    Detail(usize, Value),
}

fn load_directory(tx: &Sender<ListUpdate>) -> Result<()> {
    let data = crate::fetch(crate::ANCHORS)?;
    let anchors = crate::activity_anchors(&data)?;
    let rows = anchors.iter().map(|(id, anchor)| {
        json!({"id":id.to_string(),"name":anchor["nickname"].as_str().unwrap_or("未知主播"),
               "status":if anchor["live_status"] == 0 || anchor["live_status"] == 2 {"未开播"} else {""}})
    }).collect();
    // 先显示活动页的原始顺序，再补标题。关闭弹窗后停止发起新请求。
    if tx.send(ListUpdate::Rooms(Ok(rows))).is_ok() {
        for (i, (id, _)) in anchors.into_iter().enumerate() {
            let data = crate::room_info(id).unwrap_or_default();
            if tx.send(ListUpdate::Detail(i, data)).is_err() {
                break;
            }
        }
    }
    Ok(())
}

fn fill_room_detail(row: &mut Value, data: &Value) {
    row["title"] = json!(
        data["data"]["title"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("暂无标题")
    );
    row["status"] = json!(match crate::offline(data) {
        Ok(true) => "未开播",
        Ok(false) if data["data"]["area_id"] == 218 => "直播中",
        Ok(false) if data["data"]["area_id"].is_u64() => "非饥荒分区",
        _ => "待核实",
    });
}

#[derive(Default)]
struct Dashboard {
    schedule: Schedule,
    campaign_busy: bool,
    campaign_error: Option<String>,
    account_busy: bool,
    account_requested: Option<Instant>,
    account: Option<Value>,
    account_at: i64,
    login: Option<Child>,
    preview_pending: usize,
    steam_error: bool,
    community_error: bool,
    news_at: i64,
    enabled: bool,
    ids: Vec<String>,
    listing: Option<Receiver<ListUpdate>>,
    listings: Vec<Value>,
    list_error: Option<String>,
    checking: Option<Receiver<String>>,
    checked_input: String,
    report: String,
    switching: Option<Receiver<(Vec<String>, Option<u64>)>>,
    using_recommendations: bool,
    no_progress_room: Option<u64>,
    next_room: Option<u64>,
    playback: Option<Playback>,
    retry: i64,
    error: Option<String>,
}

fn room_ids(input: &str) -> Result<Vec<String>> {
    input
        .split([' ', ',', '，', '\t', '\n'])
        .filter(|s| !s.is_empty())
        .map(|s| match s.parse::<u64>() {
            Ok(n @ 1..) => Ok(n.to_string()),
            _ => Err("房间号只能填写正整数，多个房间用空格或逗号分隔".into()),
        })
        .collect()
}

fn describe_room(id: &str, data: &Value, recommended: Option<&[String]>) -> String {
    let status = match crate::offline(data) {
        Ok(true) => "未开播",
        Ok(false) if data["data"]["area_id"] == 218 => "直播中 · 饥荒",
        Ok(false) if data["data"]["area_id"].is_u64() => "直播中 · 非饥荒分区",
        Ok(false) => "直播中 · 分区未知",
        Err(_) => "查询失败",
    };
    let room = data["data"]["room_id"].as_u64().map(|n| n.to_string());
    let tag = match (recommended, room) {
        (Some(list), Some(room)) if list.contains(&room) => "活动推荐",
        (Some(_), Some(_)) => "未列入推荐，资格未知",
        _ => "资格未知",
    };
    format!("{id} · {status} · {tag}")
}

impl Dashboard {
    fn current_room(&self) -> Option<u64> {
        self.playback.as_ref()?.latest["room"].as_u64()
    }

    fn apply_selection(&mut self, ids: Vec<String>, room: Option<u64>) {
        self.no_progress_room = None;
        self.next_room = None;
        if room.is_none() || self.current_room() != room {
            self.playback = None;
        }
        self.using_recommendations = room.is_none();
        self.ids = ids;
        self.retry = 0;
    }

    fn click(&mut self, msg: Value) -> Result<()> {
        self.error = None;
        let input = msg["rooms"].as_str().unwrap_or_default();
        match msg["action"].as_str().unwrap_or_default() {
            "list" if self.listing.is_none() => {
                let (tx, rx) = mpsc::channel();
                self.listing = Some(rx);
                self.list_error = None;
                thread::spawn(move || {
                    if let Err(e) = load_directory(&tx) {
                        let _ = tx.send(ListUpdate::Rooms(Err(e)));
                    }
                });
            }
            "closeList" => {
                self.listing = None;
                self.listings.clear();
                self.list_error = None;
            }
            "refresh" => {
                self.schedule.next = 0;
                self.account_at = 0;
                self.news_at = 0;
            }
            "login" if self.login.is_none() && !self.account_busy => {
                self.login = Some(
                    Command::new(env::current_exe().map_err(|e| e.to_string())?)
                        .args(["login", "--once"])
                        .env("DST_DROPS_SCHEDULED", "1")
                        .stdin(Stdio::piped())
                        .spawn()
                        .map_err(|e| e.to_string())?,
                );
                self.account = None;
            }
            "check" if self.checking.is_none() => {
                self.checked_input = input.to_owned();
                self.report.clear();
                let mut ids = room_ids(input)?;
                if ids.is_empty() {
                    ids.push(
                        self.current_room()
                            .ok_or("请先输入要检测的房间号")?
                            .to_string(),
                    );
                }
                let (tx, rx) = mpsc::channel();
                self.checking = Some(rx);
                thread::spawn(move || {
                    let list = crate::recommendations().ok();
                    let lines = ids
                        .iter()
                        .map(|id| {
                            let data = crate::room_info(id.parse().unwrap()).unwrap_or_default();
                            describe_room(id, &data, list.as_deref())
                        })
                        .collect::<Vec<_>>();
                    let _ = tx.send(lines.join("\n"));
                });
            }
            "select" if self.enabled && self.switching.is_none() && !input.trim().is_empty() => {
                let ids = room_ids(input).unwrap_or_default();
                let (tx, rx) = mpsc::channel();
                self.switching = Some(rx);
                thread::spawn(move || {
                    let room = crate::select(&ids).ok().flatten();
                    let _ = tx.send((ids, room));
                });
            }
            "start" if !self.enabled => {
                self.ids = room_ids(input).unwrap_or_default();
                self.using_recommendations = self.ids.is_empty() && !input.trim().is_empty();
                self.enabled = true;
                self.retry = 0;
                self.schedule.next = 0;
                self.schedule.verified = None;
            }
            "stop" => {
                self.no_progress_room = None;
                self.next_room = None;
                self.switching = None;
                self.enabled = false;
                self.using_recommendations = false;
                self.retry = 0;
            }
            "rules" => open(crate::progress::PAGE)?,
            "rooms" => open("https://link.bilibili.com/p/eden/news#/newsDetail?id=1891")?,
            "binding" => open("https://accounts.klei.com/account/info")?,
            "details" => open(crate::KLEI)?,
            "steam" | "community" => {
                let (source, fallback) = if msg["action"] == "steam" {
                    (
                        Source::Steam,
                        "https://store.steampowered.com/news/app/322330",
                    )
                } else {
                    (Source::Keylol, preview::INDEX)
                };
                let notice = self
                    .schedule
                    .previews
                    .get(source, self.schedule.last.as_ref(), now());
                open(notice.map_or(fallback, |n| &n.url))?;
            }
            _ => {}
        }
        Ok(())
    }

    fn receive(&mut self, event: Event) {
        match event {
            Event::Click(msg) => {
                if let Err(e) = self.click(msg) {
                    self.error = Some(e);
                }
            }
            Event::Klei(at, res) => {
                self.campaign_busy = false;
                self.campaign_error = res.as_ref().err().cloned();
                self.schedule.update(res, at);
            }
            Event::Account(data) => {
                self.account_busy = false;
                self.account = data;
                self.account_at = now();
            }
            Event::Preview(update) => {
                self.preview_pending -= 1;
                match update.source {
                    Source::Steam => self.steam_error = update.notice.is_err(),
                    Source::Keylol => self.community_error = update.notice.is_err(),
                }
                self.schedule.apply_preview(update, now());
            }
        }
    }

    fn player_exited(&mut self, code: Option<i32>, at: i64) {
        self.playback = None;
        if code != Some(0) && !self.ids.is_empty() && !self.using_recommendations {
            self.using_recommendations = true;
            self.retry = 0;
        } else {
            self.retry = if code == Some(0) { 0 } else { at + 60 };
        }
    }

    fn tick(&mut self, tx: &Sender<Event>) {
        let at = now();
        if let Some(rx) = &self.listing {
            loop {
                match rx.try_recv() {
                    Ok(ListUpdate::Rooms(Ok(rows))) => self.listings = rows,
                    Ok(ListUpdate::Rooms(Err(e))) => self.list_error = Some(e),
                    Ok(ListUpdate::Detail(i, data)) => {
                        fill_room_detail(&mut self.listings[i], &data)
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.listing = None;
                        break;
                    }
                }
            }
        }
        if let Some(result) = self.checking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.checking = None;
            self.report = result;
        }
        if let Some((ids, room)) = self.switching.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.switching = None;
            self.apply_selection(ids, room);
        }
        if let Some(login) = &mut self.login
            && !matches!(login.try_wait(), Ok(None))
        {
            self.login = None;
            self.account_at = 0;
            self.account = None;
        }
        if !self.campaign_busy && self.schedule.next <= at {
            self.campaign_busy = true;
            let tx = tx.clone();
            thread::spawn(move || {
                let _ = tx.send(Event::Klei(at, scheduler::load()));
            });
        }
        let check_progress = self.playback.as_ref().is_some_and(|p| {
            p.watch.due(Instant::now()) && !self.account_requested.is_some_and(|t| p.watch.due(t))
        });
        if !self.account_busy
            && self.login.is_none()
            && (at >= self.account_at + 300 || check_progress)
        {
            self.account_busy = true;
            self.account_requested = Some(Instant::now());
            let tx = tx.clone();
            thread::spawn(move || {
                let _ = tx.send(Event::Account(account()));
            });
        }
        if self.preview_pending == 0 && at >= self.news_at + 3600 {
            self.news_at = at;
            self.preview_pending = 2;
            let tx = tx.clone();
            scheduler::request_previews(move |update| {
                let _ = tx.send(Event::Preview(update));
            });
        }
        if !self.enabled
            || !self.schedule.can_play(at)
            || self.account.as_ref().and_then(|a| a["binding"].as_i64()) != Some(1)
        {
            self.playback = None;
            self.retry = 0;
        } else if let Some(p) = &mut self.playback {
            match p.child.0.try_wait() {
                Ok(None) => {
                    if let Some(latest) = p.reports.try_iter().last() {
                        let playing = latest["elapsed"].as_u64().unwrap_or(0) > 0
                            && latest["stalled"] == false;
                        p.watch.observe(
                            Instant::now(),
                            playing,
                            self.account.as_ref().and_then(|v| v["seconds"].as_u64()),
                        );
                        p.latest = latest;
                        if self.switching.is_none() && !self.account_busy {
                            self.check_progress();
                        }
                    }
                }
                Ok(Some(exit)) => self.player_exited(exit.code(), at),
                Err(_) => self.player_exited(None, at),
            }
        } else if at >= self.retry {
            let next = self.next_room.take().map(|id| [id.to_string()]);
            let ids = if let Some(ref ids) = next {
                &ids[..]
            } else if self.using_recommendations {
                &[][..]
            } else {
                &self.ids
            };
            // 无进度自动换房时保留完整业务脚本，手动选房或重新开始后再尝试精简。
            match Playback::start(ids, self.no_progress_room.is_some()) {
                Ok(p) => self.playback = Some(p),
                Err(e) => {
                    self.error = Some(e);
                    self.retry = at + 60;
                }
            }
        }
    }

    fn check_progress(&mut self) {
        let Some(room) = self.current_room() else {
            return;
        };
        let Some(player) = &mut self.playback else {
            return;
        };
        let watch = &mut player.watch;
        // 只采用到达期限后才发起的查询，不能用上一次轮询的缓存触发切换。
        if self.account_requested.is_some_and(|t| watch.due(t)) {
            let (tx, rx) = mpsc::channel();
            watch.searching = Some(rx);
            watch.waiting = false;
            thread::spawn(move || {
                let next = crate::recommendations()
                    .ok()
                    .and_then(|ids| crate::select(&other_rooms(ids, room)).ok().flatten())
                    .filter(|id| *id != room);
                let _ = tx.send(next);
            });
        }
        if let Some(next) = watch.replacement(Instant::now()) {
            self.no_progress_room = Some(room);
            self.next_room = Some(next);
            self.using_recommendations = true;
            self.playback = None;
            self.retry = 0;
        }
    }

    fn snapshot(&self) -> Value {
        let at = now();
        let (phase, _) = campaign::status(
            self.schedule.last.as_ref(),
            at,
            self.schedule.verified.is_some(),
        );
        let data = self.schedule.last.as_ref().map(|c| {
            json!({
                "name":c.name,"images":c.images,"start":c.start,"end":c.end
            })
        });
        let notice = |source| {
            self.schedule
                .previews
                .get(source, self.schedule.last.as_ref(), at)
                .map(|n| json!({"title":n.title,"start":n.start,"end":n.end}))
        };
        json!({"phase":format!("{phase:?}"),"campaign":data,"campaignBusy":self.campaign_busy,
            "campaignError":self.campaign_error,"checked":self.schedule.verified,"next":self.schedule.next,
            "account":self.account,"accountBusy":self.account_busy,"accountAt":self.account_at,
            "login":self.login.is_some(),"steam":notice(Source::Steam),"community":notice(Source::Keylol),
            "steamError":self.steam_error,"communityError":self.community_error,"previewBusy":self.preview_pending>0,
            "enabled":self.enabled,"ids":self.ids,
            "listing":self.listing.is_some(),"listings":self.listings,"listError":self.list_error,
            "checking":self.checking.is_some(),"checkedInput":self.checked_input,"report":self.report,
            "switching":self.switching.is_some(),"usingRecommendations":self.using_recommendations,
            "noProgressRoom":self.no_progress_room,
            "lookingForRoom":self.playback.as_ref().is_some_and(|p|p.watch.searching.is_some()),
            "waitingForRoom":self.playback.as_ref().is_some_and(|p|p.watch.waiting),
            "running":self.playback.is_some(),"player":self.playback.as_ref().map(|p|&p.latest),
            "retry":self.retry,"error":self.error})
    }
}

pub fn run(
    hwnd: HWND,
    ctrl: &ICoreWebView2Controller,
    web: &ICoreWebView2,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let (tx, rx) = mpsc::channel();
    let actions = tx.clone();
    let mut dashboard = Dashboard::default();
    let mut last = Value::Null;
    unsafe {
        let mut size = RECT::default();
        GetClientRect(hwnd, &mut size)?;
        ctrl.SetBounds(size)?;
        web.Settings()?.SetAreDefaultContextMenusEnabled(false)?;
        web.Settings()?.SetIsStatusBarEnabled(false)?;
        let mut token = 0;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut source = PWSTR::null();
                    args.Source(&mut source)?;
                    if CoTaskMemPWSTR::from(source).to_string() != "about:blank" {
                        return Ok(());
                    }
                    let mut raw = PWSTR::null();
                    args.WebMessageAsJson(&mut raw)?;
                    if let Ok(value) = serde_json::from_str(&CoTaskMemPWSTR::from(raw).to_string())
                    {
                        let _ = actions.send(Event::Click(value));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.NavigateToString(&HSTRING::from(include_str!("desktop.html")))?;
        if SetTimer(Some(hwnd), 1, 180, None) == 0 {
            return Err("窗口定时器启动失败".into());
        }
        let mut msg = MSG::default();
        let memory = web.cast::<ICoreWebView2_19>().ok();
        let mut background = false;
        while IsWindow(Some(hwnd)).as_bool() && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd == hwnd && msg.message == WM_TIMER && msg.wParam.0 == 1 {
                for event in rx.try_iter() {
                    if matches!(&event,Event::Click(v) if v["action"]=="ready") {
                        last = Value::Null;
                    }
                    dashboard.receive(event);
                }
                dashboard.tick(&tx);
                let hidden = !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool();
                if hidden != background {
                    background = hidden;
                    if let Some(web) = &memory {
                        let _ = web.SetMemoryUsageTargetLevel(if hidden {
                            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                        } else {
                            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                        });
                    }
                    SetTimer(Some(hwnd), 1, if hidden { 1000 } else { 180 }, None);
                }
                if hidden {
                    continue;
                }
                let state = dashboard.snapshot();
                if state != last {
                    web.PostWebMessageAsJson(&HSTRING::from(state.to_string()))?;
                    last = state;
                }
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        web.remove_WebMessageReceived(token)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_requires_fifteen_minutes_and_a_fresh_query() {
        let start = Instant::now();
        let mut watch = ProgressWatch::default();
        let at = |n| start + Duration::from_secs(n);
        for i in 0..=900 {
            watch.observe(at(i), true, Some(0));
        }
        assert!(!watch.due(at(899)));
        assert!(watch.due(at(900)));
        watch.observe(at(901), true, Some(300));
        assert!(!watch.due(at(1800)));
        assert!(watch.due(at(1801)));
        watch.observe(at(902), true, Some(0));
        assert!(!watch.due(at(1801)));
        watch.observe(at(903), true, None);
        assert!(!watch.due(at(9999)));
        watch.observe(at(904), true, Some(0));
        watch.observe(at(905), false, Some(0));
        assert!(!watch.due(at(9999)));
        watch.observe(at(906), true, Some(0));
        watch.observe(at(1906), true, Some(0));
        assert!(!watch.due(at(1906)));
    }

    #[test]
    fn no_alternative_retries_after_five_minutes_unless_progress_resumes() {
        let at = Instant::now();
        let mut watch = ProgressWatch::default();
        watch.observe(at, true, Some(123));
        let (tx, rx) = mpsc::channel();
        watch.searching = Some(rx);
        tx.send(None).unwrap();
        assert_eq!(watch.replacement(at), None);
        assert!(watch.waiting);
        assert!(!watch.due(at + Duration::from_secs(299)));
        assert!(watch.due(at + Duration::from_secs(300)));
        watch.observe(at + Duration::from_secs(1), true, Some(124));
        assert!(!watch.waiting);
        assert!(!watch.due(at + Duration::from_secs(300)));
        let (tx, rx) = mpsc::channel();
        watch.searching = Some(rx);
        tx.send(Some(42)).unwrap();
        watch.observe(at + Duration::from_secs(2), true, Some(125));
        assert_eq!(watch.replacement(at + Duration::from_secs(2)), None);
    }

    #[test]
    fn rotates_recommendations_without_reselecting_current_room() {
        let rooms = || ["1", "2", "3", "2"].map(String::from).to_vec();
        assert_eq!(other_rooms(rooms(), 2), ["3", "1"]);
        assert_eq!(other_rooms(rooms(), 9), rooms());
        assert!(other_rooms(vec!["2".into()], 2).is_empty());
    }
    #[test]
    fn room_details_keep_recommended_identity_and_distinguish_unavailable_rooms() {
        let mut row = json!({"id":"42","name":"UP"});
        fill_room_detail(
            &mut row,
            &json!({"code":0,"data":{"title":"直播标题","live_status":1,"area_id":218}}),
        );
        assert_eq!(
            row,
            json!({"id":"42","name":"UP","status":"直播中","title":"直播标题"})
        );
        fill_room_detail(&mut row, &json!({"code":0,"data":{"live_status":0}}));
        assert_eq!(row["status"], "未开播");
        fill_room_detail(
            &mut row,
            &json!({"code":0,"data":{"live_status":1,"area_id":99}}),
        );
        assert_eq!(row["status"], "非饥荒分区");
        fill_room_detail(&mut row, &Value::Null);
        assert_eq!(row["status"], "待核实");
        assert_eq!(row["title"], "暂无标题");
    }
    #[test]
    fn automatic_fallback_and_reselection() {
        let mut ui = Dashboard::default();
        ui.click(json!({"action":"select","rooms":"12"})).unwrap();
        assert!(ui.switching.is_none());
        ui.click(json!({"action":"start","rooms":"12,34"})).unwrap();
        ui.player_exited(Some(0), 100);
        assert!(!ui.using_recommendations);
        assert_eq!(ui.retry, 0);
        ui.player_exited(Some(2), 101);
        assert!(ui.using_recommendations);
        assert_eq!(ui.retry, 0);
        ui.player_exited(Some(1), 102);
        assert_eq!(ui.retry, 162);
        ui.apply_selection(vec!["56".into()], Some(56));
        assert!(!ui.using_recommendations);
        assert_eq!(ui.ids, ["56"]);
        assert_eq!(ui.retry, 0);
        ui.apply_selection(vec!["78".into()], None);
        assert!(ui.using_recommendations);
        let (_tx, rx) = mpsc::channel();
        ui.switching = Some(rx);
        ui.click(json!({"action":"stop"})).unwrap();
        assert!(!ui.using_recommendations);
        assert!(ui.switching.is_none());
    }

    #[test]
    fn detection_uses_canonical_room_id_and_does_not_infer_ineligibility() {
        let room = json!({"code":0,"data":{"live_status":1,"room_id":42,"area_id":218}});
        assert!(describe_room("1", &room, Some(&["42".into()])).contains("活动推荐"));
        assert!(describe_room("1", &room, Some(&["3".into()])).contains("资格未知"));
        assert!(describe_room("1", &room, None).contains("直播中"));
        assert!(
            describe_room("1", &json!({"code":0,"data":{"live_status":0}}), None)
                .contains("未开播")
        );
        assert!(describe_room("1", &Value::Null, None).contains("查询失败"));
    }
    #[test]
    fn active_campaign_requires_current_binding_even_after_success() {
        let at = now();
        let mut ui = Dashboard::default();
        ui.click(json!({"action":"start","rooms":"21167793"}))
            .unwrap();
        ui.receive(Event::Klei(
            at,
            Ok(Some(Campaign {
                name: "Current".into(),
                start: at - 60,
                end: at + 3600,
                images: Default::default(),
            })),
        ));
        ui.news_at = at;
        let (tx, _) = mpsc::channel();
        for account in [
            Some(json!({"binding":-1})),
            Some(json!({"binding":0})),
            None,
        ] {
            ui.receive(Event::Account(Some(json!({"binding":1,"seconds":300}))));
            ui.retry = at + 60;
            ui.tick(&tx);
            assert_eq!(ui.retry, at + 60);
            ui.receive(Event::Account(account.clone()));
            ui.tick(&tx);
            let view = ui.snapshot();
            assert_eq!(view["account"], json!(account));
            assert_eq!(view["retry"], 0);
            assert_eq!(view["enabled"], true);
            assert_eq!(view["running"], false);
        }
    }

    #[test]
    fn past_campaign_does_not_start_desktop_playback() {
        let mut ui = Dashboard::default();
        let at = now();
        ui.click(json!({"action":"start","rooms":""})).unwrap();
        ui.receive(Event::Account(Some(json!({"binding":1,"seconds":0}))));
        ui.receive(Event::Klei(
            at,
            Ok(Some(Campaign {
                name: "Previous".into(),
                start: at - 3600,
                end: at - 1,
                images: Default::default(),
            })),
        ));
        ui.news_at = at;
        let (tx, _) = mpsc::channel();
        ui.tick(&tx);
        let view = ui.snapshot();
        assert_eq!(view["phase"], "Ended");
        assert_eq!(view["account"]["seconds"], 0);
        assert_eq!(view["running"], false);
        assert_eq!(view["enabled"], true);
    }

    #[test]
    fn invalid_input_uses_recommendations() {
        let mut ui = Dashboard::default();
        ui.click(json!({"action":"start","rooms":"12,abc"}))
            .unwrap();
        assert!(ui.enabled && ui.using_recommendations);
        ui.click(json!({"action":"stop"})).unwrap();
        ui.click(json!({"action":"start","rooms":"12， 34"}))
            .unwrap();
        assert_eq!(ui.ids, ["12", "34"]);
        assert!(ui.enabled);
        ui.click(json!({"action":"stop"})).unwrap();
        assert!(!ui.enabled);
        assert!(room_ids("").unwrap().is_empty());
    }
}
