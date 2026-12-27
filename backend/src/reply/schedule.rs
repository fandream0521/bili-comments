#[test]
fn v2_schedule_cross_midnight() {
    let mut r = Rules {
        start: 22 * 60,
        end: 120,
        days: [true, false, false, false, false, false, false],
        ..Rules::default()
    };
    assert!(r.allowed(MONDAY + DAY + 1800));
    assert!(!r.allowed(MONDAY + DAY + 7200));
    assert!(!r.allowed(MONDAY + 1800));
    assert!(r.allowed(MONDAY + 22 * 3600));
    r.start = r.end;
    assert!(!r.allowed(MONDAY + 7200));
}

use super::events::{Event, Seen, Source};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

const DAY: i64 = 86400;
const OFFSET: i64 = 28800;
// 2026-01-05 00:00 Beijing, a Monday. Fixed inputs make replays reproducible.
pub const MONDAY: i64 = 1767542400;
pub const WEEK: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
fn day(t: i64) -> i64 {
    (t + OFFSET).div_euclid(DAY)
}
fn weekday(t: i64) -> usize {
    (day(t) + 3).rem_euclid(7) as usize
}
pub fn label(t: i64) -> String {
    let min = (t + OFFSET).rem_euclid(DAY) / 60;
    format!("{} {:02}:{:02}", WEEK[weekday(t)], min / 60, min % 60)
}
pub fn clock(s: &str) -> Result<i64> {
    let Some((h, m)) = s.trim().split_once(':') else {
        anyhow::bail!("时间请按 09:00 格式填写")
    };
    ensure!(
        (1..=2).contains(&h.len())
            && m.len() == 2
            && h.bytes().chain(m.bytes()).all(|c| c.is_ascii_digit()),
        "时间请按 09:00 格式填写"
    );
    let (h, m) = (h.parse::<i64>()?, m.parse::<i64>()?);
    ensure!(h < 24 && m < 60, "小时应在 0–23，分钟应在 0–59");
    Ok(h * 60 + m)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub simulate: bool,
    pub days: [bool; 7],
    pub all_day: bool,
    pub defer: bool,
    pub start: i64,
    pub end: i64,
    pub check: i64,
    pub delay: i64,
    pub ttl: i64,
    pub gap: i64,
    pub user: i64,
    pub thread: i64,
    pub hour: i64,
    pub daily: i64,
    pub max_len: i64,
    pub video: String,
    pub knowledge: String,
    pub model: String,
}
impl Default for Rules {
    fn default() -> Self {
        Self {
            simulate: false,
            days: [true; 7],
            all_day: false,
            defer: false,
            start: 540,
            end: 1320,
            check: 10,
            delay: 3,
            ttl: 120,
            gap: 5,
            user: 30,
            thread: 60,
            hour: 4,
            daily: 15,
            max_len: 150,
            video: "模拟视频".into(),
            knowledge: "模拟资料".into(),
            model: "模拟模型".into(),
        }
    }
}

impl Rules {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.days.iter().any(|x| *x), "至少选择一个星期");
        ensure!(
            (0..1440).contains(&self.start) && (0..1440).contains(&self.end),
            "时段无效"
        );
        for (n, name, min, max) in [
            (self.check, "检查间隔", 1, 1440),
            (self.delay, "延迟", 0, 1440),
            (self.ttl, "有效期", 1, 10080),
            (self.gap, "最小间隔", 1, 1440),
            (self.user, "用户冷却", 0, 10080),
            (self.thread, "讨论冷却", 0, 10080),
            (self.hour, "每小时额度", 1, 60),
            (self.daily, "每日额度", 1, 1440),
            (self.max_len, "最长回复", 1, 2000),
        ] {
            ensure!((min..=max).contains(&n), "{name}应为 {min} 至 {max} 的整数");
        }
        ensure!(
            !self.video.trim().is_empty()
                && !self.knowledge.trim().is_empty()
                && !self.model.trim().is_empty(),
            "请选择视频、资料和模型范围"
        );
        Ok(())
    }
    fn allowed(&self, t: i64) -> bool {
        if self.all_day {
            return self.days[weekday(t)];
        }
        let min = (t + OFFSET).rem_euclid(DAY) / 60;
        if self.start < self.end {
            self.days[weekday(t)] && (self.start..self.end).contains(&min)
        } else if self.start > self.end {
            (min >= self.start && self.days[weekday(t)])
                || (min < self.end && self.days[weekday(t - DAY)])
        } else {
            false
        }
    }
    fn window(&self, t: i64) -> Option<i64> {
        if self.allowed(t) {
            return Some(t);
        }
        if !self.defer || (!self.all_day && self.start == self.end) {
            return None;
        }
        let first = day(t) * DAY - OFFSET + if self.all_day { 0 } else { self.start * 60 };
        (0..=7)
            .map(|i| first + i * DAY)
            .find(|&x| x >= t && self.allowed(x))
    }
}

#[derive(Clone)]
pub(crate) struct Record {
    pub at: i64,
    pub author: String,
    pub bv: String,
    pub root: String,
}
pub struct Preview {
    pub at: Option<i64>,
    pub reason: String,
    pub steps: Vec<String>,
}
impl Preview {
    pub fn stop(why: &str) -> Self {
        Self {
            at: None,
            reason: why.into(),
            steps: Vec::new(),
        }
    }
}

pub(super) fn plan(r: &Rules, e: &Event, now: i64, history: &[Record], platform: i64) -> Preview {
    let mut result = Preview::stop("超过有效期，转人工复核");
    let expiry = e.created + r.ttl * 60;
    result.steps.push(format!(
        "原始提及 {}，有效至 {}",
        label(e.created),
        label(expiry)
    ));
    let mut at = now.max(e.created + r.delay * 60);
    result.steps.push(format!(
        "检查 {}，延迟 {} 分钟后最早 {}",
        label(now),
        r.delay,
        label(at)
    ));
    let mut bound = |name: &str, until: i64| {
        if until > at {
            at = until;
            result.steps.push(format!("{name}，推迟至 {}", label(at)));
        }
    };
    let latest = |matches: &dyn Fn(&Record) -> bool| {
        history
            .iter()
            .filter(|s| matches(s))
            .map(|s| s.at)
            .max()
            .unwrap_or(0)
    };
    bound("账号最小间隔", latest(&|_| true) + r.gap * 60);
    bound(
        "同用户冷却",
        latest(&|s| s.author == e.author) + r.user * 60,
    );
    bound(
        "同讨论冷却",
        latest(&|s| s.bv == e.bv && s.root == e.root) + r.thread * 60,
    );
    bound("平台等待", platform);
    // Recheck quotas after each window change. A cross-midnight shift changes the actual quota day.
    while at < expiry {
        let Some(open) = r.window(at) else {
            result.reason = "不在允许时段，转人工复核".into();
            return result;
        };
        if open > at {
            at = open;
            result.steps.push(format!("顺延至下个窗口 {}", label(at)));
        }
        if at >= expiry {
            return result;
        }
        let mut hour: Vec<i64> = history
            .iter()
            .filter(|s| s.at > at - 3600 && s.at <= at)
            .map(|s| s.at)
            .collect();
        let daily = history
            .iter()
            .filter(|s| day(s.at) == day(at) && s.at <= at)
            .count();
        if daily >= r.daily as usize {
            at = (day(at) + 1) * DAY - OFFSET;
            result
                .steps
                .push(format!("当日额度已满，{} 重新计算", label(at)));
        } else if hour.len() >= r.hour as usize {
            hour.sort_unstable();
            at = hour[hour.len() - r.hour as usize] + 3600;
            result
                .steps
                .push(format!("滚动小时额度已满，{} 释放", label(at)));
        } else {
            result.at = Some(at);
            result.reason = format!("模拟可处理时间 · {}", label(at));
            return result;
        }
    }
    result
}

pub const CASES: [&str; 17] = [
    "他人明确 @ 当前账号",
    "普通回复称呼",
    "正文出现同名 @",
    "本人提及自己",
    "提及其他 UID",
    "导入的旧评论",
    "启用前的历史通知",
    "同一评论多次通知",
    "同一用户连续提及",
    "同一讨论连续提及",
    "一小时额度已满",
    "当天额度已满",
    "休眠两小时后检查",
    "资料不足",
    "超过回复长度",
    "平台要求等待",
    "下一次定时检查才发现",
];
pub fn simulate(r: &Rules, case: usize, created: i64, paused: bool) -> Preview {
    if paused {
        return Preview::stop("全局暂停或访问受限");
    }
    if !r.simulate {
        return Preview::stop("模拟已关闭，请在规则中启用「仅模拟」");
    }
    if let Err(e) = r.validate() {
        return Preview::stop(&e.to_string());
    }
    let mut e = Event::example(created);
    let mut enabled = created - 86400;
    let mut seen = Seen::default();
    let mut history = vec![];
    let mut platform = 0;
    let mut now = created;
    match case {
        0 => {}
        1 => e.source = Source::Reply,
        2 => e.source = Source::Text,
        3 => e.author = "23".into(),
        4 => e.targets = vec!["123".into()],
        5 => e.source = Source::Imported,
        6 => enabled = created,
        7 => {
            let _ = seen.accept("23", enabled, &e);
            e.notice = "102".into();
        }
        8..=11 => {
            let n = match case {
                10 => r.hour,
                11 => r.daily,
                _ => 1,
            };
            for i in 0..n {
                let at = if case == 11 {
                    day(created) * DAY - OFFSET
                } else {
                    created - 60
                };
                history.push(Record {
                    at,
                    author: if case == 8 {
                        e.author.clone()
                    } else {
                        format!("9{i}")
                    },
                    bv: e.bv.clone(),
                    root: if case == 9 {
                        e.root.clone()
                    } else {
                        format!("9{i}")
                    },
                });
            }
        }
        12 => now += ((120 + r.check - 1) / r.check) * r.check * 60,
        13 => return Preview::stop("没有完整依据，转人工复核"),
        14 => return Preview::stop(&format!("回复超过设定的 {} 字，转人工复核", r.max_len)),
        15 => platform = created + 1800,
        16 => now += r.check * 60,
        _ => return Preview::stop("未知模拟场景"),
    }
    if let Err(reason) = seen.accept("23", enabled, &e) {
        return Preview::stop(reason);
    }
    let mut result = plan(r, &e, now, &history, platform);
    if let Some(note) = match case {
        8 | 9 => Some("假设上次回复在提及前 1 分钟"),
        10 => Some("假设滚动小时额度在提及前 1 分钟用完"),
        11 => Some("假设当日额度已在零点用完"),
        12 => Some("假设休眠两小时后，在下个检查点恢复"),
        16 => Some("假设刚错过检查，需等一个检查间隔"),
        _ => None,
    } {
        result.steps.insert(0, note.into());
    }
    result
        .steps
        .insert(0, "模拟通知的作者、目标 UID 和提及类型通过校验".into());
    result
}

#[test]
fn v2_schedule_limits_and_replay() {
    let t = MONDAY + 10 * 3600;
    let mut r = Rules {
        simulate: true,
        ..Default::default()
    };
    for i in [1, 2, 3, 4, 5, 6, 7, 12, 13, 14] {
        assert!(simulate(&r, i, t, false).at.is_none(), "{i}");
    }
    for (i, mins) in [(0, 3), (8, 29), (9, 59), (10, 59), (15, 30)] {
        assert_eq!(simulate(&r, i, t, false).at, Some(t + mins * 60));
    }
    assert!(simulate(&r, 0, t, true).at.is_none());
    assert_eq!(simulate(&r, 16, t, false).at, Some(t + 600));
    r.check = 5;
    assert_eq!(simulate(&r, 16, t, false).at, Some(t + 300));
    assert!(simulate(&r, 11, t, false).at.is_none());
    r.defer = true;
    assert!(simulate(&r, 0, MONDAY + 22 * 3600 - 60, false).at.is_none());
    r.ttl = 1440;
    assert_eq!(simulate(&r, 11, t, false).at, Some(MONDAY + DAY + 9 * 3600));
    r.all_day = true;
    assert_eq!(simulate(&r, 11, t, false).at, Some(MONDAY + DAY));
    r.ttl = r.delay;
    assert!(simulate(&r, 0, t, false).at.is_none());
    assert!(clock("25:00").is_err());
    assert!(clock("-1:20").is_err());
    assert_eq!(clock("09:08").unwrap(), 548);
    r.hour = -1;
    assert!(r.validate().is_err());
}
