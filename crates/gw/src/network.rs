use gw_replica::{
    link::{Delivery, Link},
    stream::{Buffered, Catchup, Row},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    version: u32,
    packets: Vec<Packet>,
    expect_through: i64,
    expect_gaps: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    at_ms: u64,
    frame: Frame,
    via: Route,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Frame {
    Snapshot(i64),
    Row(i64),
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Route {
    Stream { channel: u8, delay_ms: u64 },
    Datagram { delay_ms: u64, copy_ms: Option<u64> },
    Drop,
}

#[derive(Default)]
struct State {
    cursor: Buffered<i64, 64>,
    through: Option<i64>,
    gaps: usize,
    events: Vec<Value>,
}
impl State {
    fn apply(&mut self, frames: Vec<(u64, Frame)>) {
        for (at, frame) in frames {
            let (kind, seq, result) = match frame {
                Frame::Snapshot(n) => (
                    "snapshot",
                    n,
                    match self.cursor.snapshot(n) {
                        Catchup::Stale => "stale",
                        Catchup::Resnapshot => {
                            self.through = None;
                            "incomplete"
                        }
                        Catchup::Ready(rows) => {
                            self.through = Some(rows.last().copied().unwrap_or(n));
                            if rows.is_empty() { "ready" } else { "replayed" }
                        }
                    },
                ),
                Frame::Row(n) => (
                    "row",
                    n,
                    match self.cursor.row(n, &n) {
                        Row::Apply => {
                            self.through = Some(n);
                            "applied"
                        }
                        Row::Resnapshot => {
                            self.through = None;
                            self.gaps += 1;
                            "gap"
                        }
                        Row::Ignore => {
                            if self.through.is_some() {
                                "ignored"
                            } else {
                                "waiting"
                            }
                        }
                    },
                ),
            };
            self.events.push(
                json!({"at_ms":at,"frame":kind,"seq":seq,"result":result,"through":self.through}),
            );
        }
    }
}
fn simulate(trace: &Trace, split: bool) -> Result<Value, String> {
    if trace.version != 1 || trace.packets.is_empty() || trace.packets.len() > 10000 {
        return Err("expected v1 trace with 1..10000 packets".into());
    }
    let mut link = Link::new(20000);
    let mut state = State::default();
    let mut drops = 0;
    for (i, p) in trace.packets.iter().enumerate() {
        if split {
            while let Some(next) = link.next_due().filter(|&t| t < p.at_ms) {
                state.apply(link.advance(next).unwrap());
            }
        }
        state.apply(
            link.advance(p.at_ms)
                .map_err(|e| format!("packet {i}: {e:?}"))?,
        );
        let delivery = match p.via {
            Route::Stream { channel, delay_ms } => Delivery::Stream { channel, delay_ms },
            Route::Datagram { delay_ms, copy_ms } => Delivery::Datagram { delay_ms, copy_ms },
            Route::Drop => {
                drops += 1;
                Delivery::Drop
            }
        };
        link.send(p.frame, delivery)
            .map_err(|e| format!("packet {i}: {e:?}"))?;
    }
    while let Some(next) = link.next_due() {
        state.apply(link.advance(if split { next } else { u64::MAX }).unwrap());
    }
    Ok(
        json!({"version":1,"events":state.events,"through":state.through,"gaps":state.gaps,"dropped":drops}),
    )
}
pub fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [op, path] = args else {
        return Err("usage: gw network run|verify FILE.json".into());
    };
    if !matches!(op.as_str(), "run" | "verify") {
        return Err("expected network run or verify".into());
    }
    let trace: Trace = serde_json::from_slice(&std::fs::read(path)?)?;
    let report = simulate(&trace, false)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    if op == "verify" {
        if report != simulate(&trace, true)? {
            return Err("delivery changed with polling frequency".into());
        }
        if report["through"] != trace.expect_through || report["gaps"] != trace.expect_gaps {
            return Err("unexpected network recovery result".into());
        }
    }
    Ok(())
}
