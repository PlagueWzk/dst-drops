use crate::Result;
use serde_json::Value;

pub const PAGE: &str = "https://live.bilibili.com/blackboard/starve-2020-pc.html";

pub(crate) const REWARDS: [(&str, u64); 3] = [("头像", 30), ("背景", 90), ("皮肤", 180)];

pub fn describe(value: &Value) -> Result<String> {
    if value["code"] != 0 {
        return Err("B 站进度查询失败，未获取有效时长".into());
    }
    match value["bind_status"].as_i64() {
        Some(-1) => return Ok("B 站 · 当前会话未登录，请重新扫码。观看进度未知。".into()),
        Some(0) => return Ok("B 站 · 当前账号未绑定科雷，无法累计观看时长。".into()),
        Some(1) => (),
        _ => return Err("B 站返回的绑定状态无法识别".into()),
    }
    let seconds = value["duration"].as_u64().ok_or("B 站未返回有效观看时长")?;
    let mut lines = vec![format!(
        "B 站 · 已绑定 · 平台累计 {} 分 {:02} 秒",
        seconds / 60,
        seconds % 60
    )];
    for (name, minutes) in REWARDS {
        let left = (minutes * 60).saturating_sub(seconds);
        let state = if left == 0 {
            "时长达标".to_owned()
        } else {
            format!("还差 {} 分 {:02} 秒", left / 60, left % 60)
        };
        lines.push(format!("{name} · {minutes} 分钟 · {state}"));
    }
    lines.push("接口未确认活动期次和到账状态，活动切换时请核对是否已清零。".into());
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn anonymous_or_unbound_is_not_zero_progress() {
        for (status, expected) in [(-1, "未登录"), (0, "未绑定")] {
            let report = describe(&json!({"code":0,"bind_status":status,"duration":0})).unwrap();
            assert!(report.contains(expected));
            assert!(!report.contains("平台累计"));
        }
        for data in [
            json!({"code":-1}),
            json!({"code":0,"bind_status":1}),
            json!({"code":0,"bind_status":1,"duration":-1}),
        ] {
            assert!(describe(&data).is_err());
        }
    }

    #[test]
    fn thresholds_are_in_seconds_and_do_not_imply_delivery() {
        for (seconds, count) in [
            (0, 0),
            (1799, 0),
            (1800, 1),
            (5399, 1),
            (5400, 2),
            (10799, 2),
            (10800, 3),
            (15000, 3),
        ] {
            let report = describe(
                &json!({"code":0,"bind_status":1,"duration":seconds,"front_award_img":"old-image"}),
            )
            .unwrap();
            assert_eq!(report.matches("时长达标").count(), count);
            assert!(!report.contains("已到账"));
            assert!(!report.contains("old-image"));
            if seconds == 10799 {
                assert!(report.contains("还差 0 分 01 秒"));
            }
        }
    }
}
