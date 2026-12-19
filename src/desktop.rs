use crate::{
    Result,
    campaign::{self, Campaign, now},
    open,
    preview::{self, Source, Update},
    scheduler::{self, Player, Schedule},
};
use dst_drops_bili::login::Session;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

enum Event {
    Click(Value),
    Klei(i64, Result<Option<Campaign>>),
    Account(i64, Option<Value>),
    Preview(Update),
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
    latest: Value,
    watch: ProgressWatch,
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
               "status":if anchor["live_status"] == 0 || anchor["live_status"] == 2 {"未开播"} else if anchor["live_status"] == 1 {"开播中"} else {"待核实"}})
    }).collect();
    // 先按活动页顺序显示房间，再逐个补齐标题和分区。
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
    login: Option<Receiver<Result<Session>>>,
    session: Option<Arc<Session>>,
    preview_pending: usize,
    steam_error: bool,
    community_error: bool,
    news_at: i64,
    enabled: bool,
    auto_stop: bool,
    completed: bool,
    login_warning: bool,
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

    fn load_rooms(&mut self) {
        if self.listing.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.listing = Some(rx);
        self.list_error = None;
        thread::spawn(move || {
            if let Err(e) = load_directory(&tx) {
                let _ = tx.send(ListUpdate::Rooms(Err(e)));
            }
        });
    }

    fn start(&mut self, input: &str) {
        self.completed = false;
        self.ids = room_ids(input).unwrap_or_default();
        self.using_recommendations = self.ids.is_empty() && !input.trim().is_empty();
        self.enabled = true;
        self.retry = 0;
        self.schedule.next = 0;
        self.schedule.verified = None;
        self.account = None;
        self.account_at = 0;
    }

    fn stop(&mut self) {
        self.playback = None;
        self.no_progress_room = None;
        self.next_room = None;
        self.switching = None;
        self.enabled = false;
        self.using_recommendations = false;
        self.retry = 0;
    }

    fn click(&mut self, msg: Value) -> Result<()> {
        self.error = None;
        let input = msg["rooms"].as_str().unwrap_or_default();
        match msg["action"].as_str().unwrap_or_default() {
            "refresh" => {
                self.completed = false;
                self.load_rooms();
                self.schedule.next = 0;
                self.account_at = 0;
                self.news_at = 0;
            }
            "login" if self.login.is_none() && !self.account_busy => {
                self.completed = false;
                let (tx, rx) = mpsc::channel();
                self.login = Some(rx);
                thread::spawn(move || {
                    let _ = tx.send(Session::login());
                });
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
            "start"
                if self.session.is_none()
                    || self.account.as_ref().is_some_and(|a| a["binding"] == -1) =>
            {
                self.login_warning = true;
            }
            "start" if !self.enabled => self.start(input),
            "start" => self.account_at = 0,
            "stop" => self.stop(),
            "autoStopOn" => {
                self.auto_stop = true;
                if self.enabled {
                    self.account_at = 0;
                }
            }
            "autoStopOff" => self.auto_stop = false,
            "rules" => open(crate::progress::PAGE)?,
            "rooms" => open("https://link.bilibili.com/p/eden/news#/newsDetail?id=1891")?,
            "binding" => open("https://accounts.klei.com/account/info")?,
            "details" => open(crate::KLEI)?,
            "reward" => open(
                self.schedule
                    .last
                    .as_ref()
                    .and_then(|c| c.images.last())
                    .and_then(|v| v.as_deref())
                    .ok_or("尚无奖励图片")?,
            )?,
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
            Event::Account(requested_at, data) => {
                self.account_busy = false;
                if self.enabled && data.as_ref().is_some_and(|a| a["binding"] == -1) {
                    self.stop();
                    self.login_warning = true;
                }
                self.account = data;
                self.account_at = requested_at;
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
        if let Some(result) = self.login.as_ref().and_then(|r| r.try_recv().ok()) {
            self.login = None;
            match result {
                Ok(s) => {
                    self.playback = None;
                    self.session = Some(Arc::new(s));
                    self.account = None;
                    self.account_at = 0;
                }
                Err(e) => self.error = Some(e),
            }
        }
        let active = self.schedule.can_play(at);
        let account_predates_campaign = active
            && self
                .schedule
                .last
                .as_ref()
                .is_some_and(|c| self.account_at < c.start);
        if self.enabled
            && self.auto_stop
            && active
            && !account_predates_campaign
            && let Some(account) = &self.account
            && account["binding"] == 1
            && let Some(seconds) = account["seconds"].as_u64()
            && crate::progress::REWARDS
                .iter()
                .all(|&(_, minutes)| seconds >= minutes * 60)
        {
            self.stop();
            self.completed = true;
            self.listing = None;
        }
        if self.completed {
            return;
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
        if let Some(session) = self.session.clone()
            && !self.account_busy
            && self.login.is_none()
            && (at >= self.account_at + 300 || check_progress || account_predates_campaign)
        {
            self.account_busy = true;
            self.account_requested = Some(Instant::now());
            let tx = tx.clone();
            thread::spawn(move || {
                let _ = tx.send(Event::Account(
                    at,
                    session
                        .account()
                        .ok()
                        .map(|v| json!({"binding":v["bind_status"],"seconds":v["duration"]})),
                ));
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
            || !active
            || (self.auto_stop && account_predates_campaign && self.playback.is_none())
            || self.account.as_ref().and_then(|a| a["binding"].as_i64()) != Some(1)
        {
            self.playback = None;
            self.retry = 0;
        } else if let Some(p) = &mut self.playback {
            match p.child.finished() {
                None => {
                    if let Some(latest) = p.child.reports.try_iter().last() {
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
                Some(Ok(())) => self.player_exited(Some(0), at),
                Some(Err(e)) => {
                    self.error = Some(e);
                    self.player_exited(None, at);
                }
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
            if let Some(session) = self.session.clone() {
                self.error = None;
                self.playback = Some(Playback {
                    child: Player::start(ids, session, true),
                    latest: Value::Null,
                    watch: ProgressWatch::default(),
                });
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
            "enabled":self.enabled,"ids":self.ids,"completed":self.completed,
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

pub fn run() -> Result<()> {
    let mut ui = Dashboard::default();
    let (tx, rx) = mpsc::channel();
    ui.load_rooms();
    crate::window::run(move |action, rooms| {
        for event in rx.try_iter() {
            ui.receive(event)
        }
        if !action.is_empty() {
            ui.receive(Event::Click(json!({"action":action,"rooms":rooms})));
        }
        ui.tick(&tx);
        let mut view = ui.snapshot();
        view["loginWarning"] = json!(std::mem::take(&mut ui.login_warning));
        view["status"] = json!(ui.schedule.label(now()).1);
        view["news"] = json!(
            ui.schedule
                .previews
                .lines(ui.schedule.last.as_ref(), now())
                .join("\n")
        );
        view["signed"] = json!(ui.session.is_some());
        view
    })
    .map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_signed_out_start_warns_without_enabling_playback() {
        let mut ui = Dashboard::default();
        for _ in 0..2 {
            ui.click(json!({"action":"start","rooms":"42"})).unwrap();
            assert!(std::mem::take(&mut ui.login_warning));
            assert!(!ui.enabled);
            assert!(ui.playback.is_none());
        }
    }

    #[test]
    fn auto_stop_requires_current_bound_progress_and_pauses_polling() {
        let at = now();
        let mut ui = Dashboard::default();
        ui.start("42");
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
        let full = json!({"binding":1,"seconds":10800});
        ui.receive(Event::Account(at, Some(full.clone())));
        ui.tick(&tx);
        assert!(ui.enabled);
        ui.click(json!({"action":"autoStopOn"})).unwrap();
        ui.receive(Event::Account(at - 120, Some(full.clone())));
        ui.tick(&tx);
        assert!(ui.enabled);
        for account in [
            None,
            Some(json!({"binding":0,"seconds":10800})),
            Some(json!({"binding":1})),
            Some(json!({"binding":1,"seconds":10799})),
        ] {
            ui.receive(Event::Account(at, account));
            ui.tick(&tx);
            assert!(ui.enabled && !ui.completed);
        }
        let (child, cancelled) = Player::for_stop_test();
        ui.playback = Some(Playback {
            child,
            latest: json!({"room":42,"elapsed":400}),
            watch: ProgressWatch::default(),
        });
        ui.next_room = Some(123);
        ui.retry = at + 60;
        ui.receive(Event::Account(at, Some(full)));
        ui.tick(&tx);
        assert!(ui.completed && !ui.enabled);
        assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed));
        assert!(ui.next_room.is_none() && ui.playback.is_none());
        assert_eq!(ui.retry, 0);
        ui.schedule.next = 0;
        ui.news_at = 0;
        ui.tick(&tx);
        assert!(!ui.campaign_busy && !ui.account_busy && ui.preview_pending == 0);
        ui.click(json!({"action":"autoStopOff"})).unwrap();
        ui.start("42");
        assert!(!ui.auto_stop && !ui.completed && ui.enabled);
        assert!(ui.account.is_none());
    }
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
        ui.start("12,34");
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
        ui.start("21167793");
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
            Some(json!({"binding":0})),
            None,
            Some(json!({"binding":-1})),
        ] {
            ui.receive(Event::Account(at, Some(json!({"binding":1,"seconds":300}))));
            ui.retry = at + 60;
            ui.tick(&tx);
            assert_eq!(ui.retry, at + 60);
            ui.receive(Event::Account(at, account.clone()));
            ui.tick(&tx);
            let view = ui.snapshot();
            assert_eq!(view["account"], json!(account));
            assert_eq!(view["retry"], 0);
            let expired = account.as_ref().is_some_and(|a| a["binding"] == -1);
            assert_eq!(view["enabled"], !expired);
            assert_eq!(ui.login_warning, expired);
            assert_eq!(view["running"], false);
        }
    }

    #[test]
    fn past_campaign_does_not_start_desktop_playback() {
        let mut ui = Dashboard::default();
        let at = now();
        ui.start("");
        ui.click(json!({"action":"autoStopOn"})).unwrap();
        ui.receive(Event::Account(
            at,
            Some(json!({"binding":1,"seconds":10800})),
        ));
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
        assert_eq!(view["account"]["seconds"], 10800);
        assert!(!ui.completed);
        assert_eq!(view["running"], false);
        assert_eq!(view["enabled"], true);
    }

    #[test]
    fn invalid_input_uses_recommendations() {
        let mut ui = Dashboard::default();
        ui.start("12,abc");
        assert!(ui.enabled && ui.using_recommendations);
        ui.click(json!({"action":"stop"})).unwrap();
        ui.start("12， 34");
        assert_eq!(ui.ids, ["12", "34"]);
        assert!(ui.enabled);
        ui.click(json!({"action":"stop"})).unwrap();
        assert!(!ui.enabled);
        assert!(room_ids("").unwrap().is_empty());
    }
}
