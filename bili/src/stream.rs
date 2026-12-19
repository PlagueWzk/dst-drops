use crate::{login::Session, watch::Watch};
use serde_json::Value;
use std::{
    io::{self, BufReader, Read},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;

fn flv(data: &Value) -> Result<(&Value, u64)> {
    let codec = data["data"]["playurl_info"]["playurl"]["stream"]
        .as_array()
        .ok_or("未取得直播流")?
        .iter()
        .flat_map(|s| s["format"].as_array())
        .flatten()
        .filter(|fmt| fmt["format_name"] == "flv")
        .flat_map(|fmt| fmt["codec"].as_array())
        .flatten()
        .find(|codec| codec["codec_name"] == "avc")
        .ok_or("房间未提供 FLV/AVC")?;
    let min = codec["accept_qn"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .filter(|q| *q > 0)
        .min()
        .ok_or("无可用画质")?;
    Ok((codec, min))
}

fn cdn(host: &str) -> bool {
    host.strip_prefix("https://").is_some_and(|s| {
        s.ends_with(".bilivideo.com")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    })
}

pub fn open(room: u64, session: Option<&Session>, seconds: u32) -> Result<impl Read> {
    let info = |qn: u64| {
        let url = format!(
            "https://api.live.bilibili.com/xlive/web-room/v2/index/getRoomPlayInfo?room_id={room}&protocol=0&format=0&codec=0&qn={qn}&platform=web"
        );
        match session {
            Some(s) => s.fetch(&url),
            None => crate::fetch(&url),
        }
    };
    let mut data = info(80)?;
    let (codec, min) = flv(&data)?;
    if codec["current_qn"] != min {
        data = info(min)?;
    }
    let (codec, lowest) = flv(&data)?;
    if codec["current_qn"] != lowest {
        return Err("实际下发画质不是最低档".into());
    }
    let path = codec["base_url"]
        .as_str()
        .filter(|p| {
            p.starts_with('/')
                && p.split('?')
                    .next()
                    .is_some_and(|path| path.ends_with(".flv"))
        })
        .ok_or("无效的 FLV 路径")?;
    let timeout = Some(Duration::from_secs(12));
    let agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_connect(timeout)
        .timeout_per_read(timeout)
        .timeout_global(Some(Duration::from_secs(u64::from(seconds) + 60)))
        .build()
        .new_agent();
    for server in codec["url_info"].as_array().into_iter().flatten() {
        let (Some(host), Some(query)) = (
            server["host"].as_str().filter(|h| cdn(h)),
            server["extra"].as_str(),
        ) else {
            continue;
        };
        // CDN 只接收播放地址，不带登录凭据，也不跟随重定向。
        if let Ok(resp) = agent
            .get(format!("{host}{path}{query}"))
            .header("Referer", "https://live.bilibili.com/")
            .call()
            && resp.status() == 200
        {
            let mut reader = BufReader::with_capacity(65536, resp.into_body().into_reader());
            let mut header = [0; 13];
            if reader.read_exact(&mut header).is_ok()
                && &header[..4] == b"FLV\x01"
                && header[4] & 1 != 0
                && header[5..] == [0, 0, 0, 9, 0, 0, 0, 0]
            {
                println!("FLV/AVC · 最低可用画质 QN {lowest} · 不解码、不渲染");
                return Ok(reader);
            }
        }
    }
    Err("没有可读取的 HTTPS FLV 节点".into())
}

// 只读取 FLV 封装。完整读完标签、核对 PreviousTagSize 后才能使用视频时间戳。
fn tag(reader: &mut impl Read) -> io::Result<(usize, Option<u32>)> {
    let mut h = [0; 11];
    reader.read_exact(&mut h)?;
    let size = u32::from_be_bytes([0, h[1], h[2], h[3]]);
    let mut video = None;
    let mut remaining = size;
    if h[0] == 9 && size > 5 {
        let mut prefix = [0; 2];
        reader.read_exact(&mut prefix)?;
        remaining -= 2;
        if prefix[0] & 15 == 7 && prefix[1] == 1 {
            video = Some(u32::from_be_bytes([h[7], h[4], h[5], h[6]]));
        }
    }
    let mut buf = [0; 16384];
    while remaining > 0 {
        let n = (remaining as usize).min(buf.len());
        reader.read_exact(&mut buf[..n])?;
        remaining -= n as u32;
    }
    let mut prev = [0; 4];
    reader.read_exact(&mut prev)?;
    if u32::from_be_bytes(prev) != size + 11 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((size as usize + 15, video))
}

pub fn receive(
    mut reader: impl Read,
    seconds: u32,
    mut watch: Option<Watch<'_>>,
    mut active: impl FnMut(u64) -> bool,
) -> Result<()> {
    let start = Instant::now();
    let mut last = None;
    let mut bytes = 13u64;
    let mut media_ms = 0u64;
    let mut video_count = 0u64;
    let mut latest = start;
    while start.elapsed().as_secs() < u64::from(seconds) {
        let (n, ts) =
            tag(&mut reader).map_err(|_| format!("FLV 数据中断或损坏，已接收 {bytes} 字节"))?;
        bytes += n as u64;
        if latest.elapsed() > Duration::from_secs(15) {
            return Err("视频时间戳已停滞".into());
        }
        if let Some(ts) = ts {
            video_count += 1;
            if let Some(old) = last.replace(ts) {
                let delta = ts.wrapping_sub(old);
                if delta == 0 {
                    continue;
                }
                if delta > 2000 {
                    return Err("直播时间戳跳变，停止统计".into());
                }
                latest = Instant::now();
                media_ms += u64::from(delta);
                if !active(start.elapsed().as_secs()) {
                    return Ok(());
                }
                if let Some(w) = watch.as_mut() {
                    w.advance(media_ms / 1000)?
                }
            }
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!(
        "接收 {elapsed:.2} 秒 · 媒体时间 {:.2} 秒 · {video_count} 个视频标签 · {bytes} 字节 · {:.1} kbps",
        media_ms as f64 / 1000.,
        bytes as f64 * 0.008 / elapsed
    );
    if media_ms == 0 {
        return Err("没有连续的视频数据".into());
    }
    Ok(())
}

#[test]
fn complete_tag_only() {
    let mut data = [
        9, 0, 0, 6, 0, 0, 42, 1, 0, 0, 0, 0x17, 1, 0, 0, 0, 1, 0, 0, 0, 17,
    ];
    assert_eq!(tag(&mut &data[..]).unwrap(), (21, Some(0x100002a)));
    assert!(tag(&mut &data[..20]).is_err());
    data[12] = 0;
    assert_eq!(tag(&mut &data[..]).unwrap().1, None);
    data[20] = 0;
    assert!(tag(&mut &data[..]).is_err());
}

#[test]
fn lowest_room_quality() {
    let data = serde_json::json!({"data":{"playurl_info":{"playurl":{"stream":[{"format":[{"format_name":"flv","codec":[{"codec_name":"avc","accept_qn":[400,250,10000]}]}]}]}}}});
    assert_eq!(flv(&data).unwrap().1, 250);
    assert!(cdn("https://a.bilivideo.com"));
    assert!(!cdn("https://example.org@a.bilivideo.com"));
}

#[test]
fn stop_before_reading_the_next_tag() {
    let tag = [
        9, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0x17, 1, 0, 0, 0, 1, 0, 0, 0, 17,
    ];
    let mut bytes = tag.repeat(3);
    bytes[tag.len() + 6] = 33;
    let mut reader = bytes.as_slice();
    receive(&mut reader, 60, None, |_| false).unwrap();
    assert_eq!(reader, tag);
}
