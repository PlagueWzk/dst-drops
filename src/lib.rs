mod campaign;
mod desktop;
mod preview;
mod progress;
mod scheduler;
mod tray;
mod window;

use dst_drops_bili::{
    ANCHORS, AREA, activity_anchors, download, fetch, offline, recommendations, room_info, select,
};
use serde_json::Value;
use std::{env, process::ExitCode, sync::Arc};

const NEWS: &str = "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid=322330&count=30&feeds=steam_community_announcements";
const KLEI: &str = "https://klei.gg/currentdrop";
type Result<T> = std::result::Result<T, String>;

fn report(data: &Value) -> Result<String> {
    let items = data["appnews"]["newsitems"]
        .as_array()
        .ok_or("Steam 公告格式变化")?;
    let mut lines = Vec::new();
    for item in items {
        let body = item["contents"].as_str().unwrap_or_default();
        let lower = body.to_ascii_lowercase();
        let detail = lower.find("klei.gg/currentdrop");
        let gid = item["gid"]
            .as_str()
            .ok_or("缺少公告编号")?
            .parse::<u64>()
            .map_err(|_| "公告编号异常")?;
        let url = format!("https://store.steampowered.com/news/app/322330/view/{gid}");
        if let Some(index) = detail {
            let intro = body[..index]
                .rsplit_once("[url")
                .map_or(&body[..index], |(text, _)| text);
            let excerpt = intro
                .rsplit([']', '\n'])
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("皮肤名称请见公告");
            lines.push(format!("最近含掉落详情链接的公告\n{excerpt}\n{url}"));
            break;
        }
        if lines.is_empty() && (lower.contains("streaming drops") || lower.contains("twitch drops"))
        {
            lines.push(format!(
                "较新掉落消息（可能是预告） · {}\n{url}",
                item["title"].as_str().unwrap_or_default()
            ));
        }
    }
    if lines.is_empty() {
        return Err("最近 30 篇公告未匹配到掉落消息，无法判断活动状态".into());
    }
    lines.push(format!("科雷详情 {KLEI}\nB 站时长要求 · 头像 30 / 背景 90 / 皮肤 180 分钟，以当期规则为准\n运行 progress 查询绑定和累计时长，到账请在游戏内核实。"));
    Ok(lines.join("\n"))
}

fn open(url: &str) -> Result<()> {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, w},
    };
    let status = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    let code = status.0 as isize;
    if code <= 32 {
        return Err(format!(
            "无法通过默认浏览器打开链接（ShellExecuteW 返回 {code}）"
        ));
    }
    println!("已请求打开 {url}");
    Ok(())
}

const ALL_OFFLINE: u8 = 2;

use dst_drops_bili::login::Session;

fn show_progress(session: &Session) -> Result<()> {
    println!("{}", progress::describe(&session.account()?)?);
    Ok(())
}

fn menu(mut session: Option<Arc<Session>>) -> Result<()> {
    use std::io::{self, Write};
    loop {
        println!(
            "\nDST Drops · 主菜单\n1  查询观看进度    2  查看活动    3  自动挂机\n4  仅监测活动      5  重新登录    Q  退出"
        );
        print!("请选择 > ");
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        if io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Ok(());
        }
        let choice = line.trim();
        let result = match choice {
            "1" | "5" => {
                if choice == "5" || session.is_none() {
                    match Session::login() {
                        Ok(s) => session = Some(Arc::new(s)),
                        Err(e) => {
                            eprintln!("{e}");
                            continue;
                        }
                    }
                }
                show_progress(session.as_ref().unwrap())
            }
            "2" => scheduler::check(),
            "3" => scheduler::monitor(Some(&[]), &mut session),
            "4" => scheduler::monitor(None, &mut session),
            "q" | "Q" => return Ok(()),
            _ => continue,
        };
        if let Err(e) = result {
            eprintln!("{e}")
        }
    }
}
fn run() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("check");
    match command {
        "check" => scheduler::check()?,
        "watch" => scheduler::monitor(None, &mut None)?,
        "auto" => scheduler::monitor(Some(&args[1..]), &mut None)?,
        "area" => open(AREA)?,
        "login" => {
            let session = Arc::new(Session::login()?);
            show_progress(&session)?;
            if !args.iter().any(|arg| arg == "--once") {
                menu(Some(session))?;
            }
        }
        "menu" => menu(None)?,
        "progress" => show_progress(&Session::login()?)?,
        "find" => {
            let room = select(&recommendations()?)?.ok_or("推荐房间均已下播")?;
            println!("已选中 B 站活动推荐房间 {room}，请核对平台累计时长");
            scheduler::play(room)?;
        }
        "account" => open("https://accounts.klei.com/account/info")?,
        "details" => open(KLEI)?,
        "pick" | "play" => {
            let Some(room) = select(&args[1..])? else {
                return Ok(ExitCode::from(ALL_OFFLINE));
            };
            let url = format!("https://live.bilibili.com/{room}");
            println!("正在播饥荒 · {url}（掉落资格需自行核实）");
            if command == "play" {
                scheduler::play(room)?;
            }
        }
        _ => println!(
            "dst-drops [menu|check|progress|watch|auto [房间号...]|login [--once]|details|account|area|find|pick 房间号...|play 房间号...]"
        ),
    }
    Ok(ExitCode::SUCCESS)
}

pub fn entry(gui: bool) -> ExitCode {
    let desktop = gui && env::args_os().len() == 1;
    match if desktop {
        desktop::run().map(|_| ExitCode::SUCCESS)
    } else {
        run()
    } {
        Ok(code) => code,
        Err(e) => {
            if desktop {
                use windows::{
                    Win32::UI::WindowsAndMessaging::*,
                    core::{HSTRING, w},
                };
                unsafe {
                    MessageBoxW(
                        None,
                        &HSTRING::from(&e),
                        w!("DST Drops · 无法打开客户端"),
                        MB_ICONERROR,
                    );
                }
            }
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore = "手动检查默认浏览器是否打开其乐预告列表"]
    fn open_community_in_default_browser() {
        open(preview::INDEX).unwrap();
    }

    #[test]
    fn distinguishes_preview_from_previous_drop() {
        let data = json!({"appnews":{"newsitems":[
            {"gid":"2","title":"Winter","contents":"New streaming drops soon"},
            {"gid":"1847286114033470","contents":"[img]photo[/img][p]The Butterfly Wardrobe [url=\"http://klei.gg/currentdrop\"]Details[/url]"}
        ]}});
        let text = report(&data).unwrap();
        assert!(text.contains("Winter"));
        assert!(text.contains("Butterfly Wardrobe"));
        assert!(!text.contains("photo"));
        assert!(!text.contains("已结束"));
    }

    #[test]
    fn does_not_reuse_dates_for_future_announcements() {
        let data = json!({"appnews":{"newsitems":[
            {"gid":"3","contents":"New skin [url=https://klei.gg/currentdrop]"},
            {"gid":"1847286114033470","contents":"klei.gg/currentdrop"}
        ]}});
        let text = report(&data).unwrap();
        assert!(text.contains("New skin"));
        assert!(!text.contains("2026-11-20"));
        assert!(report(&json!({"appnews":{"newsitems":[]}})).is_err());
    }
}
