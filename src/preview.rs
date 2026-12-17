use crate::{
    NEWS, Result,
    campaign::{self, Campaign},
    download, fetch, report,
};
use chrono::{DateTime, Datelike, NaiveDateTime};
use regex_lite::Regex;
use serde_json::Value;

pub const INDEX: &str =
    "https://keylol.com/forum.php?mod=forumdisplay&fid=251&filter=typeid&typeid=931";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Source {
    Steam,
    Keylol,
}

#[derive(Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    pub url: String,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub published: Option<i64>,
}

impl Notice {
    pub fn visible(&self, official: Option<&Campaign>, at: i64) -> bool {
        if let Some(published) = self.published {
            // Steam 公告中的时间是版本更新时间，不能替代直播掉落时间。
            return official.is_none_or(|c| published > c.start)
                && at < self.start.map_or(published + 14 * 86400, |t| t + 86400);
        }
        let (Some(start), Some(end)) = (self.start, self.end) else {
            return false;
        };
        at < end && official.is_none_or(|c| c.end <= start)
    }
}

#[derive(Default)]
pub struct Previews {
    pub steam: Option<Notice>,
    pub community: Option<Notice>,
}

pub struct Update {
    pub source: Source,
    pub notice: Result<Option<Notice>>,
    pub summary: String,
}

impl Previews {
    pub fn apply(&mut self, update: Update) {
        if let Ok(value) = update.notice {
            match update.source {
                Source::Steam => self.steam = value,
                Source::Keylol => self.community = value,
            }
        }
    }

    pub fn get(&self, source: Source, official: Option<&Campaign>, at: i64) -> Option<&Notice> {
        match source {
            Source::Steam => &self.steam,
            Source::Keylol => &self.community,
        }
        .as_ref()
        .filter(|n| n.visible(official, at))
    }

    pub fn lines(&self, official: Option<&Campaign>, at: i64) -> Vec<String> {
        let mut lines = vec![];
        if let Some(n) = self.get(Source::Steam, official, at) {
            let when = n
                .start
                .map(|s| format!(" · 版本更新 {}（非掉落时间）", campaign::beijing(s)))
                .unwrap_or_default();
            lines.push(format!("官方预告 · {}{when}\n{}", n.title, n.url));
        }
        if let Some(n) = self.get(Source::Keylol, official, at)
            && let (Some(s), Some(e)) = (n.start, n.end)
        {
            lines.push(format!(
                "社区预告 · {} · 预计 {} 至 {}（待科雷确认）\n{}",
                n.title,
                campaign::beijing(s),
                campaign::beijing(e),
                n.url
            ));
        }
        lines
    }
}

pub fn load(source: Source) -> Update {
    let mut summary = String::new();
    let notice = match source {
        Source::Steam => fetch(NEWS).and_then(|data| {
            summary = report(&data).unwrap_or_default();
            steam(&data)
        }),
        Source::Keylol => community(),
    };
    Update {
        source,
        notice,
        summary,
    }
}

fn steam(data: &Value) -> Result<Option<Notice>> {
    for item in data["appnews"]["newsitems"]
        .as_array()
        .ok_or("Steam 公告格式变化")?
    {
        let body = item["contents"].as_str().unwrap_or_default();
        let lower = body.to_ascii_lowercase();
        if lower.contains("klei.gg/currentdrop") {
            break;
        }
        if !lower.contains("streaming drops") && !lower.contains("twitch drops") {
            continue;
        }
        let published = item["date"].as_i64().ok_or("缺少发布时间")?;
        let gid = item["gid"]
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or("无效的公告编号")?;
        return Ok(Some(Notice {
            title: item["title"]
                .as_str()
                .unwrap_or("Steam 直播掉落预告")
                .into(),
            url: format!("https://store.steampowered.com/news/app/322330/view/{gid}"),
            published: Some(published),
            start: update_time(body, published),
            end: None,
        }));
    }
    Ok(None)
}

fn update_time(body: &str, published: i64) -> Option<i64> {
    let pattern=Regex::new(r"(?i)\bon ([a-z]+) ([0-9]{1,2})(?:st|nd|rd|th)? at ([0-9]{1,2})(?::([0-9]{2}))? *(am|pm) (PST|PDT)\b").unwrap();
    let c = pattern.captures(body)?;
    let year = DateTime::from_timestamp(published, 0)?.year();
    let offset = if c[6].eq_ignore_ascii_case("pst") {
        8
    } else {
        7
    };
    [year, year + 1].into_iter().find_map(|year| {
        let text = format!(
            "{} {} {} {}:{} {}",
            year,
            &c[1],
            &c[2],
            &c[3],
            c.get(4).map_or("00", |m| m.as_str()),
            &c[5]
        );
        let at = NaiveDateTime::parse_from_str(&text, "%Y %B %d %I:%M %p")
            .ok()?
            .and_utc()
            .timestamp()
            + offset * 3600;
        (at >= published && at - published <= 60 * 86400).then_some(at)
    })
}

fn latest_post(html: &str) -> Option<u64> {
    let links=Regex::new(r#"<a href="forum\.php\?mod=viewthread&amp;tid=([0-9]+)[^>]*class="[^"]*xst[^"]*">[^<]*饥荒[^<]*直播(?:皮肤|掉落)预告"#).unwrap();
    links
        .captures_iter(html)
        .filter_map(|m| m[1].parse().ok())
        .max()
}

fn community() -> Result<Option<Notice>> {
    let index = download(INDEX)?;
    let id = latest_post(&String::from_utf8_lossy(&index)).ok_or("未识别到其乐饥荒预告帖")?;
    let url = format!("https://keylol.com/forum.php?mod=viewthread&tid={id}");
    let post = download(&url)?;
    parse_post(&String::from_utf8_lossy(&post), url).map(Some)
}

fn local_time(text: &str) -> Option<i64> {
    let stamp=Regex::new(r"^([0-9]{4}年[0-9]{1,2}月[0-9]{1,2}日)(凌晨|上午|下午|晚上|中午)?([0-9]{1,2})(?:点|时|:|：)(?:([0-9]{1,2})分?)?$").unwrap();
    let m = stamp.captures(text)?;
    let mut hour = m[3].parse::<u32>().ok()?;
    if let Some(period) = m.get(2) {
        if hour > 12 {
            return None;
        }
        hour = hour % 12
            + if matches!(period.as_str(), "下午" | "晚上" | "中午") {
                12
            } else {
                0
            };
    }
    let minute = m.get(4).map_or("0", |v| v.as_str()).parse().ok()?;
    let date = chrono::NaiveDate::parse_from_str(&m[1], "%Y年%m月%d日").ok()?;
    Some(date.and_hms_opt(hour, minute, 0)?.and_utc().timestamp() - 8 * 3600)
}

fn parse_post(html: &str, url: String) -> Result<Notice> {
    let body = html
        .split_once("id=\"postmessage_")
        .and_then(|(_, s)| s.split_once("</td>"))
        .ok_or("无法读取预告正文")?
        .0;
    let plain = Regex::new("<[^>]+>").unwrap().replace_all(body, " ");
    let plain = plain.replace("&nbsp;", " ");
    let pattern=Regex::new(r"直播皮肤(?:为|：|:)\s*([^\r\n]{1,50}?)\s*活动时间[：:]\s*([0-9]+年[^\s~～至]+)\s*[~～至]\s*([0-9]+年[^\s，。]+)").unwrap();
    let m = pattern
        .captures(&plain)
        .ok_or("预告未包含可核实的皮肤名和完整起止时间")?;
    let start = local_time(&m[2]).ok_or("社区预告开始时间无法识别")?;
    let end = local_time(&m[3]).ok_or("社区预告截止时间无法识别")?;
    let title = m[1].trim();
    if start >= end || title.is_empty() || title.contains(char::is_control) {
        return Err("社区预告内容无效".into());
    }
    Ok(Notice {
        title: title.into(),
        url,
        start: Some(start),
        end: Some(end),
        published: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::Schedule;
    use serde_json::json;

    const POST: &str = r#"<td id="postmessage_21753036">版本更新凌晨2点<br>直播皮肤为捕鸟陷阱<br />
活动时间：2026年12月18日凌晨1点~2027年1月15日凌晨1点<br /></td>"#;

    #[test]
    fn separates_cross_year_estimate_and_steam_update() {
        let list = r#"<a href="forum.php?mod=viewthread&amp;tid=1058292&amp;extra=foo" class="s xst">《饥荒联机版》冬季盛宴+直播皮肤预告</a>"#;
        assert_eq!(latest_post(list), Some(1058292));
        let n = parse_post(POST, String::new()).unwrap();
        assert_eq!(n.title, "捕鸟陷阱");
        assert_eq!(campaign::beijing(n.start.unwrap()), "2026-12-18 01:00:00");
        assert_eq!(campaign::beijing(n.end.unwrap()), "2027-01-15 01:00:00");
        let s=steam(&json!({"appnews":{"newsitems":[{"gid":"1851729137120755","date":1797013435,"contents":"streaming drops on December 17th at 10am PST."}]}})).unwrap().unwrap();
        assert_eq!(s.start.unwrap() - n.start.unwrap(), 3600);
        assert!(!n.visible(None, n.end.unwrap()));
        assert!(parse_post(&POST.replace("2027年", "2025年"), String::new()).is_err());
    }

    #[test]
    fn forecasts_only_accelerate_and_never_authorize_playback() {
        let mut s = Schedule::default();
        let n = parse_post(POST, String::new()).unwrap();
        let start = n.start.unwrap();
        s.update(Ok(None), start - 7200);
        s.apply_preview(
            Update {
                source: Source::Keylol,
                notice: Ok(Some(n)),
                summary: String::new(),
            },
            start - 7200,
        );
        assert_eq!(s.next, start - 6300);
        for (delta, wait) in [
            (90000, 3600),
            (86401, 1),
            (86400, 900),
            (3600, 300),
            (601, 1),
            (600, 60),
            (7, 7),
            (0, 60),
            (-3600, 60),
            (-3601, 300),
            (-21601, 3600),
        ] {
            let at = start - delta;
            s.update(Ok(None), at);
            assert_eq!(s.next - at, wait);
            assert!(!s.can_play(at));
        }
        let official = || {
            Some(Campaign {
                name: "Confirmed".into(),
                start: start + 30,
                end: start + 5000,
                images: Default::default(),
            })
        };
        s.update(Ok(official()), start);
        assert!(
            s.previews
                .get(Source::Keylol, s.last.as_ref(), start)
                .is_none()
        );
        assert_eq!(s.next, start + 30);
        assert!(!s.can_play(start + 30));
        s.update(Ok(official()), start + 30);
        assert!(s.can_play(start + 30));
    }
}
