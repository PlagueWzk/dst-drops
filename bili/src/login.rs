use qrcode::{Color, QrCode};
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::{
    io::Write,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PASSPORT: &str = "https://passport.bilibili.com/x/passport-login/web/qrcode/";
const LIVE: &str = "https://api.live.bilibili.com/";
pub const UA: &str = concat!("dst-drops-native/", env!("CARGO_PKG_VERSION"));
pub struct Session(String, String);

fn safe(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_graphic() && !matches!(c, b'"' | b'\\' | b';'))
}

// URL、登录响应和会话只经过匿名管道，禁止跟随跳转。
fn request(url: &str, session: Option<&Session>) -> Result<(String, Value), String> {
    exchange(url, session, None)
}

fn exchange(
    url: &str,
    session: Option<&Session>,
    post: Option<(u64, Option<String>)>,
) -> Result<(String, Value), String> {
    if !safe(url)
        || !(url.starts_with(LIVE)
            || session.is_none() && url.starts_with(PASSPORT)
            || post.is_some() && url.starts_with("https://live-trace.bilibili.com/xlive/")
            || url == "https://api.bilibili.com/x/web-interface/nav")
    {
        return Err("请求地址无效".into());
    }
    let mut config = format!("url = \"{url}\"\n");
    if let Some(Session(value, csrf)) = session {
        if let Some((room, body)) = post {
            config.push_str(&format!("request = POST\nreferer = \"https://live.bilibili.com/{room}\"\nheader = \"Origin: https://live.bilibili.com\"\nheader = \"Cookie: SESSDATA={value}; bili_jct={csrf}\"\n"));
            if let Some(json) = body {
                config.push_str(&format!(
                    "header = \"Content-Type: application/json\"\ndata = {}\n",
                    Value::String(json)
                ));
            } else {
                config.push_str("data = \"\"\n");
            }
        } else {
            config.push_str(&format!("cookie = \"SESSDATA={value}\"\n"));
        }
    }
    let mut child = Command::new("curl.exe")
        .creation_flags(0x08000000)
        .args([
            "-q",
            "-fs",
            "--globoff",
            "--user-agent",
            UA,
            "--max-time",
            "12",
            "--referer",
            "https://live.bilibili.com/",
            "-D",
            "-",
            "-K",
            "-",
        ])
        .env_remove("SSLKEYLOGFILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 curl")?;
    let sent = child.stdin.take().unwrap().write_all(config.as_bytes());
    let out = child.wait_with_output().map_err(|_| "请求失败")?;
    if sent.is_err() || !out.status.success() {
        return Err("B 站请求失败，请检查网络".into());
    }
    let response = String::from_utf8_lossy(&out.stdout);
    let (headers, body) = response.rsplit_once("\r\n\r\n").ok_or("响应格式异常")?;
    let headers = headers.rsplit("\r\n\r\n").next().unwrap();
    if headers.split_whitespace().nth(1) != Some("200") {
        return Err("B 站未返回成功状态".into());
    }
    let json: Value = serde_json::from_str(body).map_err(|_| "接口响应非 JSON")?;
    if json["code"] != 0 {
        return Err(format!("B 站接口错误 {:?}", json["code"].as_i64()));
    }
    Ok((headers.into(), json))
}

struct Window(Child);
impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn display(url: &str) -> Result<Window, String> {
    if !url.starts_with("https://passport.bilibili.com/")
        && !url.starts_with("https://account.bilibili.com/")
    {
        return Err("扫码地址异常".into());
    }
    let code = QrCode::new(url.as_bytes()).map_err(|_| "二维码生成失败")?;
    let mut rows = String::new();
    for y in 0..code.width() {
        for x in 0..code.width() {
            rows.push(if code[(x, y)] == Color::Dark {
                '1'
            } else {
                '0'
            })
        }
        rows.push('\n');
    }
    let mut win = Window(
        Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-STA",
                "-WindowStyle",
                "Hidden",
                "-Command",
                include_str!("qr.ps1"),
            ])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动扫码窗口")?,
    );
    win.0
        .stdin
        .take()
        .unwrap()
        .write_all(rows.as_bytes())
        .map_err(|_| "二维码显示失败")?;
    Ok(win)
}

fn session(headers: &str) -> Result<Session, String> {
    let cookie = |name: &str| {
        headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .filter_map(|(_, v)| v.trim().split(';').next()?.strip_prefix(name))
            .find(|value| safe(value))
            .map(String::from)
    };
    Ok(Session(
        cookie("SESSDATA=").ok_or("未取得登录会话")?,
        cookie("bili_jct=").unwrap_or_default(),
    ))
}

fn duration(data: &Value) -> Result<u64, String> {
    match data["bind_status"].as_i64() {
        Some(1) => data["duration"].as_u64().ok_or("无有效平台时长".into()),
        Some(0) => Err("请先完成科雷绑定".into()),
        Some(-1) => Err("平台未识别登录会话".into()),
        _ => Err("绑定状态未知".into()),
    }
}

impl Session {
    pub fn csrf(&self) -> Result<&str, String> {
        if self.1.is_empty() {
            return Err("登录未返回 CSRF".into());
        }
        Ok(&self.1)
    }
    pub fn post(&self, url: &str, room: u64, body: Option<String>) -> Result<Value, String> {
        Ok(exchange(url, Some(self), Some((room, body)))?.1)
    }
    pub fn login() -> Result<Self, String> {
        let (_, json) = request(&format!("{PASSPORT}generate"), None)?;
        let key = json["data"]["qrcode_key"]
            .as_str()
            .filter(|k| !k.is_empty() && k.bytes().all(|c| c.is_ascii_alphanumeric()))
            .ok_or("扫码参数无效")?;
        let mut win = display(json["data"]["url"].as_str().ok_or("缺少扫码地址")?)?;
        println!("请用哔哩哔哩 App 扫码，关闭窗口可取消");
        let start = Instant::now();
        let mut scanned = false;
        while start.elapsed().as_secs() < 180 {
            thread::sleep(Duration::from_secs(3));
            if win.0.try_wait().map_err(|_| "扫码窗口异常")?.is_some() {
                return Err("扫码窗口已关闭".into());
            }
            let (headers, json) = request(&format!("{PASSPORT}poll?qrcode_key={key}"), None)?;
            match json["data"]["code"].as_i64() {
                Some(86101) => (),
                Some(86090) => {
                    if !scanned {
                        println!("已扫码，请在手机确认");
                        scanned = true;
                    }
                }
                Some(86038) => break,
                Some(0) => return session(&headers),
                _ => return Err("登录状态异常".into()),
            }
        }
        Err("二维码已过期".into())
    }
    pub fn fetch(&self, url: &str) -> Result<Value, String> {
        Ok(request(url, Some(self))?.1)
    }
    pub fn progress(&self) -> Result<u64, String> {
        duration(&self.account()?)
    }
    pub fn account(&self) -> Result<Value, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "系统时间异常")?
            .as_millis();
        let data = self.fetch(&format!(
            "{LIVE}activity_php/v1/Famine/userWatchTime?_={now}"
        ))?;
        Ok(
            serde_json::json!({"code":0,"bind_status":data["data"]["bind_status"],"duration":data["data"]["duration"]}),
        )
    }
}

#[test]
fn only_bound_duration() {
    for status in [-1, 0, 2] {
        assert!(duration(&serde_json::json!({"bind_status":status,"duration":0})).is_err());
    }
    assert_eq!(
        duration(&serde_json::json!({"bind_status":1,"duration":0})),
        Ok(0)
    );
    assert!(duration(&serde_json::json!({"bind_status":1})).is_err());
}
#[test]
fn isolated_session() {
    assert_eq!(
        session("set-cookie: other=test\r\nSet-Cookie: SESSDATA=sample%2C; Secure")
            .unwrap()
            .0,
        "sample%2C"
    );
    assert!(session("Other: SESSDATA=sample").is_err());
    assert!(session("Set-cookie: SESSDATA=bad\"").is_err());
    assert!(
        Session("sample".into(), String::new())
            .fetch("https://api.live.bilibili.com.example.org/")
            .is_err()
    );
}
