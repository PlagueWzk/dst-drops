mod campaign;
mod desktop;
mod player;
mod preview;
mod progress;
mod scheduler;
mod tray;

use serde_json::Value;
use std::{
    env,
    os::windows::process::CommandExt,
    process::{Command, ExitCode},
};

const NEWS: &str = "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid=322330&count=30&feeds=steam_community_announcements";
const AREA: &str = "https://live.bilibili.com/p/eden/area-tags?parentAreaId=6&areaId=218";
const KLEI: &str = "https://klei.gg/currentdrop";
type Result<T> = std::result::Result<T, String>;

fn fetch(url: &str) -> Result<Value> {
    serde_json::from_slice(&download(url)?).map_err(|_| "响应不是 JSON".into())
}

fn download(url: &str) -> Result<Vec<u8>> {
    let response = Command::new("curl.exe")
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args(["-q", "-fsS", "--compressed", "--max-time", "20", url])
        .output()
        .map_err(|_| "无法运行 curl.exe")?;
    if !response.status.success() {
        return Err("请求失败，请检查网络或代理".into());
    }
    Ok(response.stdout)
}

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

fn room_info(id: u64) -> Result<Value> {
    fetch(&format!(
        "https://api.live.bilibili.com/room/v1/Room/get_info?room_id={id}"
    ))
}

fn offline(data: &Value) -> Result<bool> {
    if data["code"] != 0 {
        return Err(format!("B 站接口返回 {}", data["code"]));
    }
    match data["data"]["live_status"].as_u64() {
        Some(0 | 2) => Ok(true),
        Some(1) => Ok(false),
        _ => Err("未知开播状态".into()),
    }
}

fn candidate(data: &Value) -> Result<Option<u64>> {
    if offline(data)? {
        return Ok(None);
    }
    let room = &data["data"];
    let area = room["area_id"].as_u64().ok_or("缺少分区")?;
    if area != 218 {
        return Err("不在饥荒分区".into());
    }
    Ok(Some(
        room["room_id"]
            .as_u64()
            .filter(|id| *id > 0)
            .ok_or("缺少房间号")?,
    ))
}

const ANCHORS: &str = "https://api.live.bilibili.com/activity_php/v1/Famine/recommendAnchors";

fn recommendations() -> Result<Vec<String>> {
    recommended_rooms(&fetch(ANCHORS)?)
}

fn activity_anchors(data: &Value) -> Result<Vec<(u64, &Value)>> {
    if data["code"] != 0 {
        return Err("B 站活动推荐查询失败".into());
    }
    let anchors = data["data"]["anchor_list"]
        .as_array()
        .ok_or("活动推荐列表格式异常")?;
    let mut rows = Vec::new();
    for anchor in anchors {
        if let Some(id) = anchor["room_id"].as_u64().filter(|id| *id > 0) {
            rows.push((id, anchor));
        }
    }
    Ok(rows)
}

fn recommended_rooms(data: &Value) -> Result<Vec<String>> {
    let rooms: Vec<_> = activity_anchors(data)?
        .into_iter()
        .filter(|(_, anchor)| anchor["live_status"] == 1)
        .map(|(id, _)| id.to_string())
        .collect();
    if rooms.is_empty() {
        return Err("暂无开播的活动推荐房间，请稍后重试或手动指定房间".into());
    }
    Ok(rooms)
}

fn select(ids: &[String]) -> Result<Option<u64>> {
    let mut all_offline = !ids.is_empty();
    for id in ids {
        let id = id
            .parse::<u64>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or("请提供正整数房间号")?;
        match room_info(id).and_then(|data| candidate(&data)) {
            Ok(Some(room)) => return Ok(Some(room)),
            Ok(None) => eprintln!("{id} 未开播"),
            Err(e) => {
                all_offline = false;
                eprintln!("{id} · {e}");
            }
        }
    }
    if all_offline {
        return Ok(None);
    }
    Err(format!(
        "未找到可用房间，请从分区页核实资格后提供房间号\n{AREA}"
    ))
}

fn menu() -> Result<()> {
    use std::io::{self, Write};
    let executable = env::current_exe().map_err(|e| e.to_string())?;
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
        let args: &[&str] = match line.trim() {
            "1" => &["progress"],
            "2" => &["check"],
            "3" => &["auto"],
            "4" => &["watch"],
            "5" => &["login", "--once"],
            "q" | "Q" => return Ok(()),
            _ => continue,
        };
        if let Err(e) = Command::new(&executable).args(args).status() {
            eprintln!("启动失败 · {e}");
        }
    }
}

fn run() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("check");
    match command {
        "check" => scheduler::check()?,
        "watch" => scheduler::monitor(None)?,
        "auto" => scheduler::monitor(Some(&args[1..]))?,
        "area" => open(AREA)?,
        "login" => {
            player::run(player::Mode::Login)?;
            if !args.iter().any(|arg| arg == "--once") {
                menu()?;
            }
        }
        "menu" => menu()?,
        "progress" => player::run(player::Mode::Progress)?,
        "find" => {
            let room = select(&recommendations()?)?.ok_or("推荐房间均已下播")?;
            println!("已选中 B 站活动推荐房间 {room}，请核对平台累计时长");
            player::run(player::Mode::Room(room))?;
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
                player::run(player::Mode::Room(room))?;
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
        player::run(player::Mode::Desktop).map(|_| ExitCode::SUCCESS)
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

    #[test]
    fn automatic_selection_requires_live_activity_recommendations() {
        let mut response = json!({"code":0,"data":{"anchor_list":[
            {"room_id":42,"live_status":0},
            {"room_id":0,"live_status":1},
            {"uid":7,"live_status":1},
            {"room_id":81,"live_status":1},
            {"room_id":13,"live_status":1}
        ]}});
        assert_eq!(recommended_rooms(&response).unwrap(), ["81", "13"]);
        response["code"] = json!(-352);
        assert!(recommended_rooms(&response).is_err());
        for data in [
            json!({"code":0}),
            json!({"code":0,"data":{"anchor_list":[]}}),
            json!({"code":0,"data":{"anchor_list":[{"room_id":42,"live_status":0}]}}),
        ] {
            assert!(recommended_rooms(&data).is_err());
        }
    }

    #[test]
    fn only_selects_live_dst_rooms() {
        for (status, area, expected) in [(1, 218, Some(42)), (2, 218, None), (0, 218, None)] {
            let data = json!({"code":0,"data":{"room_id":42,"live_status":status,"area_id":area}});
            assert_eq!(candidate(&data).unwrap(), expected);
        }
        assert!(candidate(&json!({"code":-352})).is_err());
        assert!(candidate(&json!({"code":0})).is_err());
        assert!(candidate(&json!({"code":0,"data":{"live_status":1,"area_id":561}})).is_err());
        assert!(offline(&json!({"code":0,"data":{"live_status":9}})).is_err());
        assert!(offline(&json!({"code":-352,"data":{"live_status":0}})).is_err());
    }
}
