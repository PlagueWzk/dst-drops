use crate::login::{Session, UA};
use dst_drops_bili::{fetch, room_info};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;
fn now_ms() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "时钟异常")?
        .as_millis() as u64)
}

fn mixin(nav: &Value) -> Result<String> {
    let mut raw = String::new();
    for field in ["img_url", "sub_url"] {
        let name = nav["data"]["wbi_img"][field]
            .as_str()
            .and_then(|u| u.rsplit('/').next()?.split_once('.'))
            .ok_or("缺少 WBI 信息")?
            .0;
        if name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("WBI 格式异常".into());
        }
        raw.push_str(name);
    }
    Ok([
        46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19,
        29, 28, 14, 39, 12, 38, 41, 13,
    ]
    .into_iter()
    .map(|i| raw.as_bytes()[i] as char)
    .collect())
}

fn query(mut params: Value, key: &str, ts: u64) -> String {
    params["wts"] = json!(ts / 1000);
    let mut fields = Vec::new();
    for (name, v) in params.as_object().unwrap() {
        let text = match v {
            Value::String(s) => s.clone(),
            _ => v.to_string(),
        };
        fields.push(format!(
            "{name}={}",
            urlencoding::encode(&text.replace(['!', '\'', '(', ')', '*'], ""))
        ));
    }
    fields.sort();
    let q = fields.join("&");
    let digest = Md5::digest(format!("{q}{key}"));
    format!("{q}&w_rid={digest:x}")
}

struct Interval {
    seconds: u64,
    timestamp: u64,
    key: String,
    rules: Vec<u64>,
}
impl Interval {
    fn read(data: &Value, last: Option<&Self>) -> Result<Self> {
        let number = |name: &str| data[name].as_u64().filter(|v| *v > 0);
        let seconds = number("heartbeat_interval")
            .or_else(|| last.map(|v| v.seconds))
            .filter(|n| *n >= 5)
            .ok_or("无效的上报间隔")?;
        let timestamp = number("timestamp")
            .or_else(|| last.map(|v| v.timestamp))
            .ok_or("缺少会话时间")?;
        let key = data["secret_key"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| last.map(|v| v.key.as_str()))
            .ok_or("缺少会话参数")?
            .to_owned();
        let rules = if data["secret_rule"].is_null() {
            last.ok_or("缺少会话规则")?.rules.clone()
        } else {
            serde_json::from_value(data["secret_rule"].clone()).map_err(|_| "会话规则格式异常")?
        };
        if rules.is_empty() || rules.iter().any(|n| *n > 5) {
            return Err("不支持的会话规则".into());
        }
        Ok(Self {
            seconds,
            timestamp,
            key,
            rules,
        })
    }
    fn sign(&self, mut text: String) -> String {
        macro_rules! mac {
            ($hash:ty) => {{
                let mut h = Hmac::<$hash>::new_from_slice(self.key.as_bytes()).unwrap();
                h.update(text.as_bytes());
                format!("{:x}", h.finalize().into_bytes())
            }};
        }
        for rule in &self.rules {
            text = match rule {
                0 => mac!(Md5),
                1 => mac!(sha1::Sha1),
                2 => mac!(sha2::Sha256),
                3 => mac!(sha2::Sha224),
                4 => mac!(sha2::Sha512),
                5 => mac!(sha2::Sha384),
                _ => unreachable!(),
            }
        }
        text
    }
}

pub struct Watch<'a> {
    session: &'a Session,
    room: u64,
    parent: u64,
    uid: u64,
    device: [String; 2],
    wbi: String,
    interval: Interval,
    seq: u64,
    started: Instant,
    received: u64,
}
impl<'a> Watch<'a> {
    pub fn start(session: &'a Session, room: u64) -> Result<Self> {
        let info = room_info(room)?;
        let data = &info["data"];
        if data["live_status"] != 1 || data["area_id"] != 218 {
            return Err("已离开饥荒直播".into());
        }
        let parent = data["parent_area_id"].as_u64().ok_or("缺少主分区")?;
        let uid = data["uid"].as_u64().ok_or("缺少主播信息")?;
        let csrf = session.csrf()?;
        let wbi = mixin(&session.fetch("https://api.bilibili.com/x/web-interface/nav")?)?;
        let spi = fetch("https://api.bilibili.com/x/frontend/finger/spi")?;
        let device = [
            spi["data"]["b_3"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("无设备信息")?
                .to_owned(),
            Uuid::new_v4().to_string(),
        ];
        let q = query(json!({"csrf":csrf}), &wbi, now_ms()?);
        session
            .post(
                &format!(
                    "https://api.live.bilibili.com/xlive/web-room/v1/index/roomEntryAction?{q}"
                ),
                room,
                Some(json!({"room_id":room,"platform":"pc"}).to_string()),
            )
            .map_err(|e| format!("进房失败 · {e}"))?;
        let ts = now_ms()?;
        let q = query(
            json!({"id":[parent,218,0,room],"device":device,"ruid":uid,"ts":ts,"is_patch":0,"heart_beat":[],"ua":UA,"web_location":"444.8","csrf":csrf}),
            &wbi,
            ts,
        );
        let reply = session
            .post(
                &format!("https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/E?{q}"),
                room,
                None,
            )
            .map_err(|e| format!("初始化直播会话失败 · {e}"))?;
        let interval = Interval::read(&reply["data"], None)?;
        println!("已进房 · 上报间隔 {} 秒", interval.seconds);
        Ok(Self {
            session,
            room,
            parent,
            uid,
            device,
            wbi,
            interval,
            seq: 0,
            started: Instant::now(),
            received: 0,
        })
    }
    pub fn advance(&mut self, received: u64) -> Result<()> {
        let i = &self.interval;
        if !due(
            self.started.elapsed().as_secs(),
            received.saturating_sub(self.received),
            i.seconds,
        ) {
            return Ok(());
        }
        let ts = now_ms()?;
        let seq = self.seq + 1;
        let [b, u] = &self.device;
        // 协议按字段顺序序列化，不能使用按键名排序的 JSON 对象。
        let payload = format!(
            r#"{{"platform":"web","parent_id":{},"area_id":218,"seq_id":{seq},"room_id":{},"buvid":{},"uuid":{},"ets":{},"time":{},"ts":{ts}}}"#,
            self.parent,
            self.room,
            json!(b),
            json!(u),
            i.timestamp,
            i.seconds
        );
        let q = query(
            json!({"s":i.sign(payload),"id":[self.parent,218,seq,self.room],"device":self.device,"ruid":self.uid,"ets":i.timestamp,"benchmark":i.key,"time":i.seconds,"ts":ts,"trackid":-99998,"ua":UA,"web_location":"444.8","csrf":self.session.csrf()?}),
            &self.wbi,
            ts,
        );
        let reply = self.session.post(
            &format!("https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/X?{q}"),
            self.room,
            None,
        )?;
        self.interval = Interval::read(&reply["data"], Some(i))?;
        self.seq = seq;
        self.started = Instant::now();
        self.received = received;
        println!("已接收媒体 {received} 秒 · 第 {seq} 次上报成功，待平台结算");
        Ok(())
    }
}
fn due(elapsed: u64, received: u64, interval: u64) -> bool {
    elapsed >= interval && received >= interval
}

#[test]
fn requires_both_clocks() {
    assert!(!due(59, 100, 60));
    assert!(!due(100, 59, 60));
    assert!(due(60, 60, 60));
}
#[test]
fn interval_update() {
    let data =
        json!({"heartbeat_interval":60,"timestamp":42,"secret_key":"test","secret_rule":[2]});
    let first = Interval::read(&data, None).unwrap();
    let second = Interval::read(
        &json!({"heartbeat_interval":30,"timestamp":43}),
        Some(&first),
    )
    .unwrap();
    assert_eq!((second.seconds, second.timestamp), (30, 43));
    assert_eq!(second.sign("test".into()), first.sign("test".into()));
    assert!(Interval::read(&json!({"secret_rule":[7]}), Some(&first)).is_err());
}
