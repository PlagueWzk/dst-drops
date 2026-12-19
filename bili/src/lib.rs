pub mod login;
pub mod stream;
pub mod watch;
use serde_json::Value;
use std::{os::windows::process::CommandExt, process::Command};
type Result<T> = std::result::Result<T, String>;
pub const AREA: &str = "https://live.bilibili.com/p/eden/area-tags?parentAreaId=6&areaId=218";

pub fn fetch(url: &str) -> Result<Value> {
    serde_json::from_slice(&download(url)?).map_err(|_| "响应不是 JSON".into())
}

pub fn download(url: &str) -> Result<Vec<u8>> {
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

pub fn room_info(id: u64) -> Result<Value> {
    fetch(&format!(
        "https://api.live.bilibili.com/room/v1/Room/get_info?room_id={id}"
    ))
}

pub fn offline(data: &Value) -> Result<bool> {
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

pub const ANCHORS: &str = "https://api.live.bilibili.com/activity_php/v1/Famine/recommendAnchors";

pub fn recommendations() -> Result<Vec<String>> {
    recommended_rooms(&fetch(ANCHORS)?)
}

pub fn activity_anchors(data: &Value) -> Result<Vec<(u64, &Value)>> {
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

pub fn select(ids: &[String]) -> Result<Option<u64>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
