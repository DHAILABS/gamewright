//! Trusted, machine-local travel parties. Clients send controls, never transforms.
//! The server runs the same fixed ticks for each traveller and filters neighbours.
use crate::game::{Input, Journey, Run};
use anyhow::{Result, ensure};
use gw_replica::{
    prediction::History,
    transport::{LIMIT, Peer},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, UdpSocket},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
const NEAR: i32 = 18000;
const PACK: usize = 24;
const CLIENTS: usize = 16;
#[derive(Serialize, Deserialize)]
struct Batch {
    epoch: u64,
    first: u64,
    inputs: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    epoch: u64,
    serial: u64,
    you: Journey,
    peers: Vec<(i32, i32)>,
}
fn encode(c: Input) -> u8 {
    ((c.forward + 1) as u8) | (((c.side + 1) as u8) << 2) | (c.action << 4) | ((c.fast as u8) << 6)
}
fn decode(n: u8) -> Option<Input> {
    if n & 3 == 3 || n & 12 == 12 || n & 128 != 0 {
        return None;
    }
    Some(Input {
        forward: (n & 3) as i32 - 1,
        side: ((n >> 2) & 3) as i32 - 1,
        action: (n >> 4) & 3,
        fast: n & 64 != 0,
    })
}
struct Player {
    epoch: u64,
    run: Run,
    seen: Instant,
    start: Instant,
}
pub fn serve(addr: SocketAddr) -> Result<()> {
    ensure!(
        addr.ip().is_loopback(),
        "private preview requires a loopback address"
    );
    let socket = UdpSocket::bind(addr)?;
    println!("{}", socket.local_addr()?);
    std::io::stdout().flush()?;
    let mut players = BTreeMap::<SocketAddr, Player>::new();
    let mut serial = 0;
    let mut buf = [0u8; LIMIT + 1];
    loop {
        let (size, from) = socket.recv_from(&mut buf)?;
        if size > LIMIT {
            continue;
        }
        let Ok(data) = serde_json::from_slice::<Batch>(&buf[..size]) else {
            continue;
        };
        if data.inputs.len() > PACK
            || data.first == 0
            || data.epoch == 0
            || data.inputs.iter().any(|&n| decode(n).is_none())
        {
            continue;
        }
        let now = Instant::now();
        players.retain(|_, p| now.duration_since(p.seen) < Duration::from_secs(30));
        if !players.contains_key(&from) {
            if data.first != 1 || players.len() >= CLIENTS {
                continue;
            }
            players.insert(
                from,
                Player {
                    epoch: data.epoch,
                    run: Run::default(),
                    seen: now,
                    start: now,
                },
            );
        }
        let p = players.get_mut(&from).unwrap();
        if p.epoch != data.epoch {
            continue;
        }
        p.seen = now;
        let allowance = 12 + (now.duration_since(p.start).as_millis() * 60 / 1000) as u64;
        for (k, n) in data.inputs.into_iter().enumerate() {
            if p.run.j.tick >= allowance {
                break;
            }
            if data.first.checked_add(k as u64) == Some(p.run.j.tick + 1) {
                p.run.step(decode(n).unwrap())?;
            }
        }
        let you = p.run.j.clone();
        let peers = players
            .iter()
            .filter(|(id, other)| {
                **id != from && (other.run.j.distance - you.distance).abs() <= NEAR
            })
            .map(|(_, other)| (other.run.j.distance, other.run.j.lane))
            .collect();
        serial += 1;
        let response = serde_json::to_vec(&Snapshot {
            epoch: data.epoch,
            serial,
            you,
            peers,
        })?;
        ensure!(response.len() <= LIMIT, "snapshot exceeds datagram budget");
        socket.send_to(&response, from)?;
    }
}
pub struct Client {
    socket: Peer,
    epoch: u64,
    pub history: History<Input, Journey>,
    serial: u64,
    pub peers: Vec<(f32, f32)>,
    due: Instant,
    corrections: usize,
    last: Instant,
}
impl Client {
    pub fn connect(addr: SocketAddr) -> Result<Self> {
        ensure!(addr.ip().is_loopback(), "local party requires loopback");
        let s = UdpSocket::bind(if addr.is_ipv4() {
            "127.0.0.1:0"
        } else {
            "[::1]:0"
        })?;
        s.connect(addr)?;
        let now = Instant::now();
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_micros() as u64;
        Ok(Self {
            socket: Peer::connected(s)?,
            epoch,
            history: History::new(0, 180),
            serial: 0,
            peers: vec![],
            due: now,
            corrections: 0,
            last: now,
        })
    }
    fn packet(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&Batch {
            epoch: self.epoch,
            first: self.history.through() + 1,
            inputs: self.history.batch(PACK).map(|(_, c)| encode(*c)).collect(),
        })?)
    }
    fn receive(&mut self, game: &mut Run) -> Result<bool> {
        let mut changed = false;
        for _ in 0..64 {
            let Some(packet) = self.socket.receive()? else {
                break;
            };
            let Ok(s) = serde_json::from_slice::<Snapshot>(&packet) else {
                continue;
            };
            if s.epoch != self.epoch
                || s.serial <= self.serial
                || s.you.tick < self.history.through()
                || s.you.tick > game.j.tick
            {
                continue;
            }
            self.serial = s.serial;
            self.last = Instant::now();
            self.peers = s
                .peers
                .iter()
                .map(|&(m, x)| (m as f32 / 1000., x as f32 / 1000.))
                .collect();
            let corrected = self.history.confirm(
                s.you.tick,
                &s.you,
                game,
                || Run::restore(s.you.clone()),
                |game, cmd| {
                    game.step(*cmd)?;
                    Ok(game.j.clone())
                },
            )?;
            if corrected == Some(true) {
                self.corrections += 1;
                changed = true
            }
        }
        Ok(changed)
    }
    pub fn update(&mut self, game: &mut Run) -> Result<bool> {
        if self.due <= Instant::now() {
            self.socket.send(&self.packet()?)?;
            self.due = Instant::now() + Duration::from_millis(33);
        }
        let corrected = self.receive(game)?;
        ensure!(
            self.last.elapsed() < Duration::from_secs(10),
            "party server unreachable for 10 seconds"
        );
        Ok(corrected)
    }
}
/// Spawn the real server. Drop, duplicate, and delay batches before UDP send.
/// Bias one local prediction to prove a correction actually reaches the player.
pub fn stress() -> Result<()> {
    let mut server = Command::new(std::env::current_exe()?)
        .args(["--serve", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<()> {
        let mut line = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut line)?;
        let addr: SocketAddr = line.trim().parse()?;
        let mut clients = vec![];
        for _ in 0..12 {
            clients.push((Client::connect(addr)?, Run::default(), None::<Vec<u8>>))
        }
        let start = Instant::now();
        let (mut dropped, mut repeated, mut late) = (0, 0, 0);
        let mut round = 0;
        loop {
            ensure!(
                start.elapsed() < Duration::from_secs(16),
                "network clients did not converge"
            );
            let target = (((start.elapsed().as_millis() + 70) * 60 / 1000) as u64).min(360);
            for (i, (c, g, delay)) in clients.iter_mut().enumerate() {
                while g.j.tick < target {
                    let cmd = if i < 6 {
                        Input {
                            forward: 1,
                            fast: true,
                            action: 3,
                            ..Default::default()
                        }
                    } else {
                        Input::default()
                    };
                    g.step(cmd)?;
                    if i == 0 && g.j.tick == 57 {
                        g.j.lane = 1700
                    }
                    ensure!(
                        c.history.record(cmd, g.j.clone()).is_some(),
                        "history exhausted"
                    );
                }
                let packet = c.packet()?;
                let slot = (round + 3 * i) % 10;
                if slot < 2 {
                    dropped += 1
                } else if slot == 3 {
                    *delay = Some(packet)
                } else {
                    c.socket.send(&packet)?;
                    if slot == 4 {
                        c.socket.send(&packet)?;
                        repeated += 1
                    }
                    if let Some(old) = delay.take() {
                        c.socket.send(&old)?;
                        late += 1
                    }
                }
                c.receive(g)?;
            }
            round += 1;
            if clients
                .iter()
                .all(|(c, _, _)| c.history.through() == 360 && c.peers.len() == 5)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(26));
        }
        ensure!(clients[0].0.corrections > 0, "missing correction");
        for (i, (_, g, _)) in clients.iter().enumerate() {
            ensure!(
                g.j.lane == 0 && g.j.stage == usize::from(i < 6),
                "authority mismatch"
            );
            ensure!(
                if i < 6 {
                    g.j.distance > NEAR
                } else {
                    g.j.distance == 0
                },
                "bad interest partition"
            )
        }
        println!(
            "{}",
            serde_json::json!({"clients":clients.len(),"ticks":360,"through":360,"visible_per_client":5,
            "corrected":clients[0].0.corrections,"dropped":dropped,"duplicated":repeated,"reordered":late})
        );
        Ok(())
    })();
    let _ = server.kill();
    server.wait()?;
    result
}
