use crate::Result;
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SOURCE: &str = "https://cdn.forums.klei.com/drops/current_campaign.json";
const GAME: &str = "Don't Starve Together";

#[derive(Debug, PartialEq)]
pub struct Campaign {
    pub name: String,
    pub start: i64,
    pub end: i64,
    pub images: [Option<String>; 3],
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Phase {
    Unknown,
    Idle,
    Upcoming,
    Active,
    Ended,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn beijing(time: i64) -> String {
    DateTime::from_timestamp(time, 0)
        .unwrap()
        .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap())
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

pub fn duration(s: i64) -> String {
    format!(
        "{} 天 {:02}:{:02}:{:02}",
        s / 86400,
        s / 3600 % 24,
        s / 60 % 60,
        s % 60
    )
}

pub fn parse(data: &Value) -> Result<Option<Campaign>> {
    let record = data.get(GAME).ok_or("科雷响应缺少饥荒联机版条目")?;
    if record.is_null() {
        return Ok(None);
    }
    let name = record["englishName"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(char::is_control))
        .ok_or("活动名称无效")?;
    let timestamp = |key: &str| {
        record[key]
            .as_i64()
            .filter(|s| (1_400_000_000..4_102_444_800).contains(s))
            .ok_or_else(|| format!("无效的秒级时间戳 {key}"))
    };
    let start = timestamp("campaignStart")?;
    let end = timestamp("campaignEnd")?;
    if end <= start {
        return Err("活动截止时间必须晚于开始时间".into());
    }
    Ok(Some(Campaign {
        name: name.to_owned(),
        start,
        end,
        images: ["icon", "portrait", "item"].map(|key| {
            record[key]
                .as_str()
                .filter(|url| url.starts_with("https://cdn.forums.klei.com/drops/image/"))
                .map(str::to_owned)
        }),
    }))
}

impl Campaign {
    pub fn phase(&self, at: i64) -> Phase {
        if at < self.start {
            Phase::Upcoming
        } else if at < self.end {
            Phase::Active
        } else {
            Phase::Ended
        }
    }

    pub fn description(&self) -> String {
        format!(
            "{} · 北京时间 {} 至 {}",
            self.name,
            beijing(self.start),
            beijing(self.end)
        )
    }
}

pub fn status(campaign: Option<&Campaign>, at: i64, fresh: bool) -> (Phase, String) {
    if !fresh {
        return (Phase::Unknown, "活动状态未知，等待科雷数据".into());
    }
    let Some(c) = campaign else {
        return (Phase::Idle, "暂无活动记录 · 下次日期未知".into());
    };
    let phase = c.phase(at);
    let text = match phase {
        Phase::Upcoming => format!(
            "下次活动 {} · 距开始 {}",
            beijing(c.start),
            duration(c.start - at)
        ),
        Phase::Active => format!(
            "进行中 · 截止 {} · 剩余 {}",
            beijing(c.end),
            duration(c.end - at)
        ),
        Phase::Ended => "已结束 · 科雷数据尚未列出下次活动日期".into(),
        _ => unreachable!(),
    };
    (phase, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn real_klei_record_and_boundaries() {
        let c = parse(
            &json!({"Don't Starve Together":{"campaignEnd":1795107600,"campaignStart":1792688400,
            "englishName":"Butterfly Wardrobe","timestamp":1792692346}}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(beijing(c.start), "2026-10-23 01:00:00");
        assert_eq!(beijing(c.end), "2026-11-20 01:00:00");
        assert_eq!(c.phase(c.start - 1), Phase::Upcoming);
        assert_eq!(c.phase(c.start), Phase::Active);
        assert!(
            status(Some(&c), c.end - 1, true)
                .1
                .ends_with("0 天 00:00:01")
        );
        assert_eq!(c.phase(c.end), Phase::Ended);
        assert_eq!(duration(90061), "1 天 01:01:01");
        assert_eq!(status(Some(&c), c.start, false).0, Phase::Unknown);
    }

    #[test]
    fn distinguishes_missing_invalid_and_empty() {
        assert!(parse(&json!({})).is_err());
        assert_eq!(parse(&json!({"Don't Starve Together":null})).unwrap(), None);
        assert_eq!(status(None, 0, true).0, Phase::Idle);
        for start in [1795107600_i64, 1795107601, 1792688400000] {
            assert!(parse(&json!({"Don't Starve Together":{"englishName":"x","campaignStart":start,"campaignEnd":1795107600}})).is_err());
        }
    }
}
