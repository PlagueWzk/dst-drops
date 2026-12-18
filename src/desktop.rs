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

struct Playback {
    child: Player,
    reports: Receiver<Value>,
    latest: Value,
}

impl Playback {
    fn start(ids: &[String]) -> Result<Self> {
        let mut child = Player::start(ids, true)?;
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
        })
    }
}

#[derive(Default)]
struct Dashboard {
    schedule: Schedule,
    campaign_busy: bool,
    campaign_error: Option<String>,
    account_busy: bool,
    account: Option<Value>,
    account_at: i64,
    login: Option<Child>,
    preview_pending: usize,
    steam_error: bool,
    community_error: bool,
    news_at: i64,
    enabled: bool,
    ids: Vec<String>,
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

impl Dashboard {
    fn click(&mut self, msg: Value) -> Result<()> {
        self.error = None;
        match msg["action"].as_str().unwrap_or_default() {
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
            "start" => {
                self.ids = room_ids(msg["rooms"].as_str().unwrap_or_default())?;
                self.enabled = true;
                self.retry = 0;
                self.schedule.next = 0;
                self.schedule.verified = None;
            }
            "stop" => {
                self.enabled = false;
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

    fn tick(&mut self, tx: &Sender<Event>) {
        let at = now();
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
        if !self.account_busy && self.login.is_none() && at >= self.account_at + 300 {
            self.account_busy = true;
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
            if !matches!(p.child.0.try_wait(), Ok(None)) {
                self.playback = None;
                self.retry = at + 60;
            } else if let Some(latest) = p.reports.try_iter().last() {
                p.latest = latest;
            }
        } else if at >= self.retry {
            match Playback::start(&self.ids) {
                Ok(p) => self.playback = Some(p),
                Err(e) => {
                    self.error = Some(e);
                    self.retry = at + 60;
                }
            }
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
    fn validates_room_choices_before_enabling() {
        let mut ui = Dashboard::default();
        assert!(
            ui.click(json!({"action":"start","rooms":"12,abc"}))
                .is_err()
        );
        assert!(!ui.enabled);
        ui.click(json!({"action":"start","rooms":"12， 34"}))
            .unwrap();
        assert_eq!(ui.ids, ["12", "34"]);
        assert!(ui.enabled);
        ui.click(json!({"action":"stop"})).unwrap();
        assert!(!ui.enabled);
        assert!(room_ids("").unwrap().is_empty());
    }
}
