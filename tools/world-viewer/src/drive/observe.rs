//! Frame statistics and conditions over the game's public JSON snapshot.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{cmp::Ordering, collections::VecDeque, time::{Duration, Instant}};

#[derive(Default)]
pub struct Timings {
    last: Option<Instant>,
    intervals: VecDeque<(Instant, f64)>,
}

impl Timings {
    fn prune(&mut self, now: Instant) {
        while self.intervals.front().is_some_and(|(at, _)| now.duration_since(*at) > Duration::from_secs(1)) {
            self.intervals.pop_front();
        }
    }

    pub fn record(&mut self, now: Instant) {
        self.prune(now);
        if let Some(last) = self.last.replace(now) {
            self.intervals.push_back((now, now.duration_since(last).as_secs_f64() * 1000.));
        }
    }

    pub fn report(&mut self, now: Instant) -> Value {
        self.prune(now);
        let mut ms: Vec<_> = self.intervals.iter().map(|(_, t)| *t).collect();
        let n = ms.len();
        if n == 0 { return json!({"median":null,"p95":null,"samples":0}); }
        ms.sort_unstable_by(f64::total_cmp);
        json!({"median":(ms[(n-1)/2] + ms[n/2])/2., "p95":ms[(95*n).div_ceil(100)-1], "samples":n})
    }
}

pub enum Condition {
    Any(Vec<Self>),
    All(Vec<Self>),
    Test { path: String, op: String, value: Value },
}

impl Condition {
    pub fn parse(spec: Value) -> Result<Self> {
        let object = spec.as_object().context("expected an until condition")?;
        for key in ["any", "all"] {
            if let Some(v) = object.get(key) {
                let children = v.as_array().context("expected condition list")?;
                ensure!(object.len() == 1 && !children.is_empty(), "expected only a nonempty {key} list");
                let items = children.iter().cloned().map(Self::parse).collect::<Result<_>>()?;
                return Ok(if key == "any" { Self::Any(items) } else { Self::All(items) });
            }
        }
        let path = spec["path"].as_str().context("missing fact path")?;
        ensure!(path.split('.').all(|s| !s.is_empty()), "invalid fact path");
        let op = spec["op"].as_str().context("missing condition op")?;
        let value = match op {
            "exists" => {
                ensure!(object.len() == 2, "exists takes only path and op");
                Value::Null
            }
            "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                ensure!(object.len() == 3, "expected path, op, value");
                let v = object.get("value").context("missing comparison value")?;
                ensure!(matches!(op, "==" | "!=") || v.is_number() || v.is_string(),
                    "ordering needs a number or string");
                v.clone()
            }
            _ => bail!("unknown condition op {op}"),
        };
        Ok(Self::Test { path: path.to_owned(), op: op.to_owned(), value })
    }

    pub fn matches(&self, facts: &Value) -> bool {
        match self {
            Self::Any(children) => children.iter().any(|c| c.matches(facts)),
            Self::All(children) => children.iter().all(|c| c.matches(facts)),
            Self::Test { path, op, value } => {
                let mut actual = facts;
                for segment in path.split('.') {
                    let item = if actual.is_array() {
                        segment.parse::<usize>().ok().and_then(|i| actual.get(i))
                    } else { actual.get(segment) };
                    let Some(item) = item else { return false; };
                    actual = item;
                }
                let order = compare(actual, value);
                match op.as_str() {
                    "exists" => true,
                    "==" => actual == value || order == Some(Ordering::Equal),
                    "!=" => actual != value && order != Some(Ordering::Equal),
                    "<" => order.is_some_and(Ordering::is_lt),
                    "<=" => order.is_some_and(Ordering::is_le),
                    ">" => order.is_some_and(Ordering::is_gt),
                    ">=" => order.is_some_and(Ordering::is_ge),
                    _ => unreachable!(),
                }
            }
        }
    }
}

fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    if let (Some(a), Some(b)) = (a.as_str(), b.as_str()) { return Some(a.cmp(b)); }
    // Preserve large integer counters and IDs, including unsigned ones.
    let integer = |v: &Value| v.as_i64().map(i128::from).or_else(|| v.as_u64().map(i128::from));
    if let (Some(a), Some(b)) = (integer(a), integer(b)) { return Some(a.cmp(&b)); }
    a.as_f64()?.partial_cmp(&b.as_f64()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_frame_intervals() {
        let mut t = Timings::default();
        let mut now = Instant::now();
        t.record(now);
        for ms in 1..=20 {
            now += Duration::from_millis(ms);
            t.record(now);
        }
        assert_eq!(t.report(now), json!({"median":10.5,"p95":19.0,"samples":20}));
        assert_eq!(t.report(now + Duration::from_secs(2))["samples"], 0);
    }

    #[test]
    fn conditions() {
        let facts = json!({"a":[null, 2], "id":u64::MAX});
        for (op, val) in [("==", 2.), ("!=", 1.), ("<", 3.), ("<=", 2.), (">", 1.), (">=", 2.)] {
            let test = Condition::parse(json!({"path":"a.1","op":op,"value":val})).unwrap();
            assert!(test.matches(&facts));
            assert!(!test.matches(&Value::Null));
        }
        assert!(Condition::parse(json!({"path":"id","op":">","value":u64::MAX-1})).unwrap().matches(&facts));
        assert!(Condition::parse(json!({"path":"a.0","op":"exists"})).unwrap().matches(&facts));
        for invalid in [json!({"all":[]}), json!({"any":true}), json!({"path":"a","op":"="}),
                        json!({"path":"a","op":"=="}), json!({"path":"a..x","op":"exists"})] {
            assert!(Condition::parse(invalid).is_err());
        }
    }
}
