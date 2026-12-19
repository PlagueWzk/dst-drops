use crate::{
    Result,
    campaign::{self, Campaign, Phase, SOURCE, now},
    preview::{self, Previews, Source, Update},
};
use std::{
    io::{self, IsTerminal, Write},
    sync::mpsc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub(crate) fn load() -> Result<Option<Campaign>> {
    campaign::parse(&crate::fetch(SOURCE)?)
}

pub fn request_previews(send: impl Fn(Update) + Send + Clone + 'static) {
    for source in [Source::Steam, Source::Keylol] {
        let send = send.clone();
        thread::spawn(move || send(preview::load(source)));
    }
}

pub fn check() -> Result<()> {
    let (tx, rx) = mpsc::channel();
    request_previews(move |update| {
        let _ = tx.send(update);
    });
    let item = load();
    let mut schedule = Schedule::default();
    let status = item.as_ref().map(|_| ()).map_err(Clone::clone);
    println!("科雷官方接口 · {SOURCE}");
    schedule.update(item, now());
    for update in rx {
        if let Err(e) = &update.notice {
            eprintln!("{:?} · {e}", update.source);
        }
        if matches!(update.notice, Ok(None)) && !update.summary.is_empty() {
            println!("{}", update.summary);
        }
        schedule.apply_preview(update, now());
    }
    let at = now();
    for line in schedule.previews.lines(schedule.last.as_ref(), at) {
        println!("{line}");
    }
    println!("{}", schedule.label(at).1);
    status
}

#[derive(Default)]
pub(crate) struct Schedule {
    pub last: Option<Campaign>,
    pub verified: Option<i64>,
    pub next: i64,
    pub previews: Previews,
}

impl Schedule {
    pub fn apply_preview(&mut self, update: Update, at: i64) {
        self.previews.apply(update);
        self.accelerate(at);
    }

    fn accelerate(&mut self, at: i64) {
        let official = self.last.as_ref();
        let confirmed = official.map(|c| c.start).filter(|&s| s > at);
        let estimates = [Source::Keylol, Source::Steam]
            .into_iter()
            .filter_map(|source| self.previews.get(source, official, at)?.start);
        for start in confirmed.into_iter().chain(estimates) {
            let delta = start - at;
            // 只提前下一次核对。预告永远不写入 last 或 verified。
            let interval = match delta {
                -3600..=600 => 60,
                -21600..=3600 => 300,
                3601..=86400 => 900,
                _ => 3600,
            };
            self.next = self.next.min(at + interval);
            for edge in [86400, 3600, 600, 0] {
                if delta > edge {
                    self.next = self.next.min(start - edge);
                }
            }
        }
    }

    pub(crate) fn label(&self, at: i64) -> (Phase, String) {
        let (phase, text) = campaign::status(self.last.as_ref(), at, self.verified.is_some());
        if self.last.as_ref().is_some_and(|c| c.end > at) {
            return (phase, text);
        }
        for (source, label) in [
            (Source::Keylol, "社区预计掉落"),
            (Source::Steam, "官方预告版本更新"),
        ] {
            if let Some(n) = self.previews.get(source, self.last.as_ref(), at)
                && let Some(start) = n.start
            {
                let remaining = if at < start {
                    format!("倒计时 {}", campaign::duration(start - at))
                } else {
                    "已到预计时间，等待科雷确认".into()
                };
                return (phase, format!("{label} · {} · {remaining}", n.title));
            }
        }
        (phase, text)
    }

    pub fn update(&mut self, item: Result<Option<Campaign>>, at: i64) {
        match item {
            Ok(record) => {
                if self.last != record || self.verified.is_none() {
                    println!(
                        "\n\x07官方确认 · {}",
                        record
                            .as_ref()
                            .map(Campaign::description)
                            .unwrap_or_else(|| "未列出活动".into())
                    );
                }
                self.last = record;
                self.verified = Some(at);
                self.next = at + 3600;
                if let Some(c) = &self.last {
                    for edge in [c.start, c.end] {
                        if edge > at {
                            self.next = self.next.min(edge);
                        }
                    }
                }
            }
            Err(e) => {
                self.verified = None;
                self.next = at + 300;
                eprintln!("\n科雷查询失败 · {e}，稍后重试");
                if let Some(c) = &self.last {
                    eprintln!("上次记录（仅供参考） · {}", c.description());
                }
            }
        }
        self.accelerate(at);
    }

    pub fn can_play(&self, at: i64) -> bool {
        self.last.as_ref().is_some_and(|c| {
            c.phase(at) == Phase::Active
                && self
                    .verified
                    .is_some_and(|v| v >= c.start && v <= at && at - v < 3660)
        })
    }
}

use dst_drops_bili::{login::Session, stream, watch::Watch};

pub(crate) struct Player {
    stop: Arc<AtomicBool>,
    pub reports: mpsc::Receiver<serde_json::Value>,
    done: mpsc::Receiver<Result<()>>,
}

impl Player {
    #[cfg(test)]
    pub(crate) fn for_stop_test() -> (Self, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        let player = Self {
            stop: stop.clone(),
            reports: mpsc::channel().1,
            done: mpsc::channel().1,
        };
        (player, stop)
    }

    pub fn start(ids: &[String], session: Arc<Session>, desktop: bool) -> Self {
        let ids = ids.to_vec();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let (tx, reports) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        thread::spawn(move || {
            let result = (|| {
                let candidates = if ids.is_empty() {
                    crate::recommendations()?
                } else {
                    ids
                };
                let room = crate::select(&candidates)?.ok_or("指定房间均已下播")?;
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                println!("正在连接房间 {room}");
                let reader = stream::open(room, Some(&session), u32::MAX)?;
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let watch = Watch::start(&session, room)?;
                let mut reported = 0;
                let mut offline = false;
                let mut account_error = None;
                let mut room_check = 30;
                let mut progress_check = 300;
                let received = stream::receive(reader, u32::MAX, Some(watch), |elapsed| {
                    if cancelled.load(Ordering::Relaxed) {
                        return false;
                    }
                    if elapsed > reported {
                        reported = elapsed;
                        if elapsed >= room_check {
                            room_check = elapsed + 30;
                            if crate::room_info(room).and_then(|d| crate::offline(&d)) == Ok(true) {
                                offline = true;
                                return false;
                            }
                        }
                        if desktop {
                            let _ = tx.send(
                                serde_json::json!({"room":room,"elapsed":elapsed,"stalled":false}),
                            );
                        } else if elapsed >= progress_check {
                            progress_check = elapsed + 300;
                            match session.progress() {
                                Ok(n) => println!("本地接收 {elapsed} 秒 · 平台累计 {n} 秒"),
                                Err(e) => {
                                    account_error = Some(e);
                                    return false;
                                }
                            }
                        }
                    }
                    !cancelled.load(Ordering::Relaxed)
                });
                if let Some(e) = account_error {
                    return Err(e);
                }
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if received.is_err()
                    && crate::room_info(room).and_then(|d| crate::offline(&d)) == Ok(true)
                {
                    offline = true
                }
                if offline { Ok(()) } else { received }
            })();
            let _ = finish.send(result);
        });
        Self {
            stop,
            reports,
            done,
        }
    }
    pub fn finished(&self) -> Option<Result<()>> {
        match self.done.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("拉流线程退出".into())),
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}

fn sign_in() -> Result<Arc<Session>> {
    let session = Session::login()?;
    println!("已绑定 · 平台累计 {} 秒", session.progress()?);
    Ok(Arc::new(session))
}
pub fn play(room: u64) -> Result<()> {
    let player = Player::start(&[room.to_string()], sign_in()?, false);
    player.done.recv().map_err(|_| "拉流线程退出")?
}
pub fn monitor(auto: Option<&[String]>, session: &mut Option<Arc<Session>>) -> Result<()> {
    if let Some(ids) = auto {
        if ids.iter().any(|s| !matches!(s.parse::<u64>(), Ok(1..))) {
            return Err("请提供正整数房间号".into());
        }
        println!("自动模式 · 按科雷时间尝试播放，B 站活动、房间资格及到账未核实。");
    } else {
        println!("仅监测 · 不启动播放器。");
    }
    println!("北京时间 · 回车退出 · {SOURCE}");
    let (quit_tx, quit) = mpsc::channel();
    thread::spawn(move || {
        if matches!(io::stdin().read_line(&mut String::new()),Ok(n) if n>0) {
            let _ = quit_tx.send(());
        }
    });
    let (tx, rx) = mpsc::channel();
    let (news_tx, news_rx) = mpsc::channel();
    let mut schedule = Schedule::default();
    let mut pending = false;
    let mut next_news = 0;
    let mut previous_news = String::new();
    let mut player: Option<Player> = None;

    let mut retry = 0;
    let mut last_line = String::new();
    let interactive = io::stdout().is_terminal();
    loop {
        let at = now();
        if let Ok((requested, item)) = rx.try_recv() {
            pending = false;
            schedule.update(item, requested);
            println!("\n下次检查 · {}", campaign::beijing(schedule.next));
            last_line.clear();
        }
        if !pending && at >= schedule.next {
            pending = true;
            let sender = tx.clone();
            thread::spawn(move || {
                let _ = sender.send((at, load()));
            });
        }
        if at >= next_news {
            next_news = at + 3600;
            let sender = news_tx.clone();
            request_previews(move |update| {
                let _ = sender.send(update);
            });
        }
        for update in news_rx.try_iter() {
            if let Err(e) = &update.notice {
                eprintln!("\n{:?} · {e}", update.source);
            }
            schedule.apply_preview(update, at);
            let text = schedule
                .previews
                .lines(schedule.last.as_ref(), at)
                .join("\n");
            if text != previous_news {
                println!("\n{text}\n下次检查 · {}", campaign::beijing(schedule.next));
                previous_news = text;
                last_line.clear();
            }
        }
        let (phase, label) = schedule.label(at);
        let allowed = schedule.can_play(at);
        if let Some(ids) = auto {
            if !allowed {
                if player.take().is_some() {
                    println!("\n已停止自动播放");
                }
                retry = 0;
            } else if let Some(child) = &mut player {
                if let Some(result) = child.finished() {
                    player = None;
                    retry = match result {
                        Ok(()) => at,
                        Err(e) => {
                            eprintln!("拉流停止 · {e} · 60 秒后重试");
                            at + 60
                        }
                    };
                }
            } else if at >= retry {
                if session.is_none() {
                    *session = Some(sign_in()?)
                } else if let Some(s) = session.as_ref() {
                    s.progress()?;
                }
                player = Some(Player::start(ids, session.as_ref().unwrap().clone(), false));
            }
        }
        let action = if phase == Phase::Active && !allowed {
            " · 等待重新确认"
        } else {
            ""
        };
        let line = format!("{label}{action}");
        if line != last_line {
            if interactive {
                print!("\r{line}          ");
                let _ = io::stdout().flush();
            } else if last_line.is_empty()
                || at % 60 == 0
                || !action.is_empty()
                || (phase == Phase::Ended && !line.contains("倒计时"))
            {
                println!("{line}");
            }
            last_line = line;
        }
        if quit.try_recv().is_ok() {
            println!();
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revalidates_at_start_stops_on_failure_and_expires_without_network() {
        let mut s = Schedule::default();
        let record = || {
            Some(Campaign {
                name: "测试".into(),
                start: 100,
                end: 5000,
                images: Default::default(),
            })
        };
        s.update(Ok(record()), 90);
        assert_eq!(s.next, 100);
        assert!(!s.can_play(99));
        assert!(!s.can_play(100));
        s.update(Ok(record()), 100);
        assert!(s.can_play(100));
        assert_eq!(s.next, 3700);
        s.update(Err("断网".into()), 3700);
        assert!(!s.can_play(3700));
        assert!(s.last.is_some());
        assert_eq!(s.next, 4000);
        s.update(Ok(record()), 4000);
        assert_eq!(s.next, 5000);
        assert!(s.can_play(4999));
        assert!(!s.can_play(5000));
        s.update(Ok(None), 5000);
        assert!(!s.can_play(5000));
    }
}
