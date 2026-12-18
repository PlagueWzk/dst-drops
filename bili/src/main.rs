//! 独立记录本地解码和平台时长。
mod login;
use dst_drops_bili::{fetch, recommendations, select};
use serde_json::Value;
use std::{
    env,
    io::Write,
    process::{Command, Stdio},
};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn public_stream(url: &str) -> bool {
    let Some((host, path)) = url.strip_prefix("https://").and_then(|s| s.split_once('/')) else {
        return false;
    };
    host.ends_with(".bilivideo.com")
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        && path.split('?').next().is_some_and(|s| s.ends_with(".m3u8"))
        && url
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'\'' | b'"' | b'\\'))
}

fn playlist(data: &Value) -> Result<String, String> {
    if data["code"] != 0 {
        return Err("B 站未提供公开播放信息".into());
    }
    let streams = data["data"]["playurl_info"]["playurl"]["stream"]
        .as_array()
        .ok_or("播放信息格式异常")?;
    for format in streams
        .iter()
        .flat_map(|s| s["format"].as_array())
        .flatten()
    {
        if format["format_name"] != "fmp4" {
            continue;
        }
        for codec in format["codec"].as_array().into_iter().flatten() {
            if codec["codec_name"] != "avc" {
                continue;
            }
            for server in codec["url_info"].as_array().into_iter().flatten() {
                if let (Some(host), Some(path), Some(query)) = (
                    server["host"].as_str(),
                    codec["base_url"].as_str(),
                    server["extra"].as_str(),
                ) {
                    let url = format!("{host}{path}{query}");
                    if public_stream(&url) {
                        return Ok(url);
                    }
                }
            }
        }
    }
    Err("无可用 HTTPS HLS 直播流".into())
}

fn decode(url: &str, seconds: u32) -> Result<(), String> {
    // 签名地址通过 stdin 的单条播放清单传递，不放入命令行、日志或临时文件。
    let mut child = Command::new("ffmpeg.exe")
        .args([
            "-nostdin",
            "-loglevel",
            "quiet",
            "-protocol_whitelist",
            "pipe,https,tls,tcp,crypto,httpproxy",
            "-f",
            "concat",
            "-safe",
            "0",
            "-hwaccel",
            "d3d11va",
            "-hwaccel_output_format",
            "d3d11",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-t",
            &seconds.to_string(),
            "-nostats",
            "-progress",
            "pipe:1",
            "-f",
            "null",
            "-",
        ])
        .env_remove("FFREPORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 ffmpeg.exe，请检查 PATH")?;
    let sent = writeln!(
        child.stdin.take().unwrap(),
        "ffconcat version 1.0\nfile '{url}'\noption referer https://live.bilibili.com/\noption rw_timeout 8000000"
    );
    let output = child.wait_with_output().map_err(|_| "解码器运行失败")?;
    let stats = String::from_utf8_lossy(&output.stdout);
    let last = |prefix: &str| {
        stats
            .lines()
            .rev()
            .find_map(|s| s.strip_prefix(prefix)?.trim().parse::<u64>().ok())
            .unwrap_or(0)
    };
    let frames = last("frame=");
    let micros = last("out_time_us=");
    if sent.is_err()
        || !output.status.success()
        || frames == 0
        || micros.saturating_add(250_000) < u64::from(seconds) * 1_000_000
    {
        return Err(format!(
            "未完成解码（{frames} 帧），请检查网络和 D3D11VA 支持"
        ));
    }
    println!("本地解码 {:.2} 秒 · {frames} 帧", micros as f64 / 1e6);
    Ok(())
}

fn main() -> Result<(), String> {
    let mut args = env::args().skip(1).peekable();
    let authenticated = args.next_if(|s| s == "--login").is_some();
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
    println!("原生解码测试 · 房间 {room}");
    let url = format!(
        "https://api.live.bilibili.com/xlive/web-room/v2/index/getRoomPlayInfo?room_id={room}&protocol=0,1&format=0,1,2&codec=0,1&qn=150&platform=web"
    );
    if !authenticated {
        println!("匿名访问，不作为掉落计时");
        return decode(&playlist(&fetch(&url)?)?, seconds);
    }
    let session = login::Session::login()?;
    let baseline = session.progress()?;
    println!("已登录并绑定 · 平台基线 {baseline} 秒");
    let stream = playlist(&session.fetch(&url)?)?;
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
        let result = decode(&stream, seconds);
        drop(tx);
        result
    });
    report()?;
    result
}

#[test]
fn only_accepts_public_playlists() {
    let data = serde_json::json!({"code":0,"data":{"playurl_info":{"playurl":{"stream":[{"format":[{"format_name":"fmp4","codec":[{"codec_name":"avc","base_url":"/stream.m3u8","url_info":[{"host":"https://a.bilivideo.com","extra":"?x=1"}]}]}]}]}}}});
    assert_eq!(
        playlist(&data).unwrap(),
        "https://a.bilivideo.com/stream.m3u8?x=1"
    );
    for url in [
        "http://a.bilivideo.com/a.m3u8",
        "https://a.bilivideo.com@example.com/x.m3u8",
        "https://a.bilivideo.com/x.m3u8?x='\n",
        "https://a.bilivideo.com/x.flv",
    ] {
        assert!(!public_stream(url));
    }
}
