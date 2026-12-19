//! 独立记录媒体接收进度和平台时长。
use dst_drops_bili::{login, stream, watch};
use dst_drops_bili::{recommendations, select};
use std::{
    env,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
fn main() -> Result<(), String> {
    let mut args = env::args().skip(1).peekable();
    let trace = args.next_if(|s| s == "--watch").is_some();
    let authenticated = trace || args.next_if(|s| s == "--login").is_some();
    let id = args.next().unwrap_or_else(|| "auto".into());
    let seconds = args
        .next()
        .unwrap_or_else(|| "30".into())
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=1800).contains(n))
        .ok_or("测试时长为 1 至 1800 秒")?;
    let ids = if id == "auto" {
        recommendations()?
    } else {
        vec![id]
    };
    let room = select(&ids)?.ok_or("房间未开播")?;
    println!("原生拉流测试 · 房间 {room}");
    if !authenticated {
        println!("匿名访问，不作为掉落计时");
        return stream::receive(stream::open(room, None, seconds)?, seconds, None, |_| true);
    }
    let session = login::Session::login()?;
    let baseline = session.progress()?;
    println!("已登录并绑定 · 平台基线 {baseline} 秒");
    let stream = stream::open(room, Some(&session), seconds)?;
    let watch = if trace {
        Some(watch::Watch::start(&session, room)?)
    } else {
        None
    };
    let start = Instant::now();
    let report = || -> Result<(), String> {
        let current = session.progress()?;
        println!(
            "实验经过 {} 秒 · 平台累计 {current} 秒 · 相对基线 {:+} 秒",
            start.elapsed().as_secs(),
            i128::from(current) - i128::from(baseline)
        );
        Ok(())
    };
    let (tx, rx) = mpsc::channel::<()>();
    let result = thread::scope(|scope| {
        scope.spawn(move || {
            while rx
                .recv_timeout(Duration::from_secs(300))
                .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout)
            {
                if let Err(e) = report() {
                    eprintln!("中途查询失败 · {e}")
                }
            }
        });
        let result = stream::receive(stream, seconds, watch, |_| true);
        drop(tx);
        result
    });
    report()?;
    result
}
