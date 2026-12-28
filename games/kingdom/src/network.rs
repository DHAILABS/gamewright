//! Shared-key parties for trusted machines. No public discovery or account service.
//! The original game authenticates. The siege campaign uses a separate encrypted protocol.
use crate::SIEGE;
use crate::game::*;
use anyhow::{Result, ensure};
use gamewright::script::Program;
use glam::Vec2;
use gw_replica::prediction::History;
use gw_replica::private::{Bandwidth, Channel, Direction};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, ErrorKind, Write},
    net::{SocketAddr, UdpSocket},
    process::{Command as Process, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const MAX: usize = 1200;
const KEY: &str = "GW_KINGDOM_KEY";
const CLIENTS: usize = if SIEGE { 100 } else { 48 };
const LATE: usize = if SIEGE { 25 } else { 12 };
enum Wire {
    Signed(hmac::Key),
    Private(Channel),
}
fn key(dir: Direction) -> Result<Wire> {
    let k = std::env::var(KEY).unwrap_or_default();
    ensure!(
        k.len() >= 32,
        "set GW_KINGDOM_KEY to a shared random secret of at least 32 bytes"
    );
    if SIEGE {
        Ok(Wire::Private(
            Channel::new(k.as_bytes(), dir)
                .ok_or_else(|| anyhow::anyhow!("channel setup failed"))?,
        ))
    } else {
        Ok(Wire::Signed(hmac::Key::new(
            hmac::HMAC_SHA256,
            k.as_bytes(),
        )))
    }
}
fn random() -> u64 {
    let mut b = [0; 8];
    SystemRandom::new().fill(&mut b).unwrap();
    u64::from_le_bytes(b).max(1)
}
fn packet(key: &mut Wire, v: &impl Serialize) -> Result<Vec<u8>> {
    let mut b = serde_json::to_vec(v)?;
    let k = match key {
        Wire::Private(c) => {
            return c
                .seal(&b)
                .ok_or_else(|| anyhow::anyhow!("oversized or exhausted packet"));
        }
        Wire::Signed(k) => k,
    };
    let tag = hmac::sign(k, &b);
    b.extend_from_slice(tag.as_ref());
    ensure!(b.len() <= MAX, "oversized datagram");
    Ok(b)
}
fn decode<T: DeserializeOwned>(key: &Wire, data: &[u8]) -> Option<T> {
    if !(33..=MAX).contains(&data.len()) {
        return None;
    }
    let k = match key {
        Wire::Private(c) => return serde_json::from_slice(&c.open(data)?).ok(),
        Wire::Signed(k) => k,
    };
    let (b, tag) = data.split_at(data.len() - 32);
    hmac::verify(k, b, tag).ok()?;
    serde_json::from_slice(b).ok()
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u8,
    id: u64,
    epoch: u64,
    serial: u64,
    from: u32,
    commands: Vec<Command>,
}
#[derive(Serialize, Deserialize)]
struct Snap {
    id: u64,
    epoch: u64,
    serial: u64,
    state: Game,
    near: Vec<[i32; 2]>,
}
struct Player {
    epoch: u64,
    serial: u64,
    at: SocketAddr,
    state: Game,
    created: Instant,
    seen: Instant,
    cast: Option<Instant>,
    rx: Bandwidth,
    tx: Bandwidth,
}
pub fn serve(addr: SocketAddr) -> Result<()> {
    let mut k = key(Direction::Snapshot)?;
    let socket = UdpSocket::bind(addr)?;
    let p = rules()?;
    let mut people = BTreeMap::<u64, Player>::new();
    println!("{}", socket.local_addr()?);
    std::io::stdout().flush()?;
    let mut buf = [0; MAX + 1];
    loop {
        let (n, addr) = match socket.recv_from(&mut buf) {
            Ok(pair) => pair,
            // Winsock reports WSAEMSGSIZE for an oversized UDP packet. Other
            // backends return a truncated packet, rejected by decode below.
            #[cfg(windows)]
            Err(e) if e.raw_os_error() == Some(10040) => continue,
            Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
            Err(e) => return Err(e.into()),
        };
        let Some(r) = decode::<Request>(&k, &buf[..n]) else {
            continue;
        };
        if r.version != if SIEGE { 3 } else { 2 }
            || r.commands.len() > 10
            || r.serial == 0
            || r.id == 0
            || r.epoch == 0
            || r.commands
                .iter()
                .any(|c| c.action > 3 || !c.dir.is_finite() || c.dir.length_squared() > 1.001)
        {
            continue;
        }
        let now = Instant::now();
        people.retain(|_, b| now.duration_since(b.seen) < Duration::from_secs(120));
        if !people.contains_key(&r.id) && people.len() >= if SIEGE { 128 } else { 64 } {
            continue;
        }
        let player = people.entry(r.id).or_insert_with(|| Player {
            epoch: r.epoch,
            serial: 0,
            at: addr,
            state: Game::default(),
            created: now,
            seen: now,
            cast: None,
            rx: Bandwidth::new(48_000, 9600, now),
            tx: Bandwidth::new(40_000, 9600, now),
        });
        if !player.rx.admit(n, now)
            || r.epoch < player.epoch
            || r.epoch == player.epoch && (r.serial <= player.serial || addr != player.at)
        {
            continue;
        }
        if r.epoch > player.epoch {
            player.at = addr;
            player.epoch = r.epoch;
        }
        player.serial = r.serial;
        player.seen = now;
        let allowance = 15 + (now.duration_since(player.created).as_secs_f64() * HZ as f64) as u32;
        let mut chain = false;
        for (i, c) in r.commands.into_iter().enumerate() {
            if player.state.tick >= allowance {
                break;
            }
            if r.from.checked_add(i as u32) == Some(player.state.tick + 1) {
                player.state.step(c, &p)?;
                if SIEGE && c.action == 3 {
                    chain = true;
                    player.cast = Some(now);
                }
            }
        }
        let pos = player.state.pos;
        if chain {
            let other = people
                .iter()
                .find(|(id, another)| {
                    **id != r.id
                        && another
                            .cast
                            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(5))
                        && pos.distance_squared(another.state.pos) < 144.
                })
                .map(|(id, _)| *id);
            if let Some(id) = other {
                for key in [id, r.id] {
                    let unit = people.get_mut(&key).unwrap();
                    unit.cast = None;
                    unit.state.aid = 300;
                }
            }
        }
        let state = people[&r.id].state.clone();
        let mut near = people
            .iter()
            .filter(|(id, b)| {
                **id != r.id
                    && now.duration_since(b.seen) < Duration::from_secs(3)
                    && state.pos.distance_squared(b.state.pos) <= 32. * 32.
            })
            .map(|(_, b)| b.state.pos)
            .collect::<Vec<_>>();
        near.sort_by(|a, b| {
            a.distance_squared(state.pos)
                .total_cmp(&b.distance_squared(state.pos))
        });
        let near = near
            .into_iter()
            .take(16)
            .map(|p| (p * 100.).round().as_ivec2().to_array())
            .collect();
        let reply = packet(
            &mut k,
            &Snap {
                id: r.id,
                epoch: r.epoch,
                serial: r.serial,
                state,
                near,
            },
        )?;
        if !people.get_mut(&r.id).unwrap().tx.admit(reply.len(), now) {
            continue;
        }
        if let Err(e) = socket.send_to(&reply, addr) {
            if !matches!(
                e.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionRefused | ErrorKind::WouldBlock
            ) {
                return Err(e.into());
            }
        }
    }
}
pub struct Client {
    socket: UdpSocket,
    key: Wire,
    id: u64,
    epoch: u64,
    serial: u64,
    accepted: u64,
    history: History<Command, Game>,
    due: Instant,
    since: Instant,
    pub peers: Vec<Vec2>,
    corrected: usize,
}
impl Client {
    pub fn connect(addr: SocketAddr, id: u64) -> Result<Self> {
        let socket = UdpSocket::bind(if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })?;
        socket.connect(addr)?;
        socket.set_nonblocking(true)?;
        let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
        ensure!(id != 0, "player id must be nonzero");
        Ok(Self {
            socket,
            id,
            key: key(Direction::Commands)?,
            epoch,
            serial: 0,
            accepted: 0,
            history: History::new(0, 120),
            peers: vec![],
            due: Instant::now(),
            since: Instant::now(),
            corrected: 0,
        })
    }
    pub fn environment() -> Result<Option<Self>> {
        let Ok(server) = std::env::var("GW_KINGDOM_SERVER") else {
            return Ok(None);
        };
        let id = std::env::var("GW_KINGDOM_PLAYER").map_or(Ok(random()), |v| v.parse())?;
        Ok(Some(Self::connect(server.parse()?, id)?))
    }
    fn build(&mut self) -> Result<Vec<u8>> {
        self.serial += 1;
        packet(
            &mut self.key,
            &Request {
                version: if SIEGE { 3 } else { 2 },
                id: self.id,
                epoch: self.epoch,
                serial: self.serial,
                from: self.history.through() as u32 + 1,
                commands: self.history.batch(10).map(|(_, c)| *c).collect(),
            },
        )
    }
    pub fn ready(&self) -> bool {
        self.accepted != 0 && !self.history.full()
    }
    pub fn record(&mut self, c: Command, g: &Game) -> Result<()> {
        ensure!(
            self.history.record(c, g.clone()) == Some(g.tick as u64),
            "history overflow"
        );
        Ok(())
    }
    fn receive(&mut self, g: &mut Game, p: &Program) -> Result<bool> {
        let mut buf = [0; MAX + 1];
        let mut changed = false;
        for _ in 0..64 {
            let n = match self.socket.recv(&mut buf) {
                Ok(n) => n,
                #[cfg(windows)]
                Err(e) if e.raw_os_error() == Some(10040) => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock
                            | ErrorKind::ConnectionRefused
                            | ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(e) => return Err(e.into()),
            };
            let Some(s) = decode::<Snap>(&self.key, &buf[..n]) else {
                continue;
            };
            if s.id != self.id
                || s.epoch != self.epoch
                || s.serial <= self.accepted
                || s.serial > self.serial
                || s.state.stage > ROUTE.len()
                || !free(s.state.pos)
            {
                continue;
            }
            if self.accepted == 0 {
                *g = s.state.clone();
                self.history = History::new(g.tick as u64, 120);
                changed = true
            } else if self.history.confirm(
                s.state.tick as u64,
                &s.state,
                g,
                || Ok::<_, anyhow::Error>(s.state.clone()),
                |g, c| {
                    g.step(*c, p)?;
                    Ok(g.clone())
                },
            )? == Some(true)
            {
                self.corrected += 1;
                changed = true
            }
            self.since = Instant::now();
            self.accepted = s.serial;
            self.peers = s
                .near
                .iter()
                .map(|p| Vec2::new(p[0] as f32, p[1] as f32) / 100.)
                .collect()
        }
        Ok(changed)
    }
    pub fn pump(&mut self, g: &mut Game, p: &Program) -> Result<bool> {
        if self.due <= Instant::now() {
            let bytes = self.build()?;
            self.socket.send(&bytes)?;
            self.due = Instant::now() + Duration::from_millis(32)
        }
        let changed = self.receive(g, p)?;
        if self.since.elapsed() > Duration::from_secs(2) {
            self.peers.clear()
        }
        if self.since.elapsed() > Duration::from_secs(8) {
            let corrections = self.corrected;
            *self = Self::connect(self.socket.peer_addr()?, self.id)?;
            self.corrected = corrections;
        }
        Ok(changed)
    }
}
pub fn stress() -> Result<()> {
    let secret = format!("{:016x}{:016x}", random(), random());
    let mut server = Process::new(std::env::current_exe()?)
        .args(["--serve", "127.0.0.1:0"])
        .env(KEY, &secret)
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<()> {
        let addr: SocketAddr = BufReader::new(server.stdout.take().unwrap())
            .lines()
            .next()
            .ok_or(anyhow::anyhow!("no server"))??
            .parse()?;
        UdpSocket::bind("127.0.0.1:0")?.send_to(&[0; MAX + 32], addr)?;
        let status = Process::new(std::env::current_exe()?)
            .args(["--clients", &addr.to_string()])
            .env(KEY, &secret)
            .status()?;
        ensure!(status.success(), "client checks failed");
        Ok(())
    })();
    let _ = server.kill();
    let _ = server.wait();
    result
}
pub fn clients(addr: SocketAddr) -> Result<()> {
    ensure!(addr.ip().is_loopback(), "stress test requires a local host");
    let p = rules()?;
    let mut party = Vec::<(Client, Game)>::new();
    let mut lost = 0;
    let mut repeated = 0;
    let mut late = 0;
    let mut resumed = false;
    let mut repaired = 0;
    let start = Instant::now();
    let mut linked = std::collections::BTreeSet::new();
    for n in 0..720 {
        while party.len() < if n < 48 { CLIENTS - LATE } else { CLIENTS } {
            party.push((
                Client::connect(addr, party.len() as u64 + 1)?,
                Game::default(),
            ))
        }
        for (i, (c, g)) in party.iter_mut().enumerate() {
            if n == 118 && i == 0 {
                repaired += c.corrected;
                *c = Client::connect(addr, c.id)?;
                *g = Game::default()
            }
            c.receive(g, &p)?;
            if g.aid > 0 {
                linked.insert(i);
            }
            if n > 118 && i == 0 && g.tick > 50 {
                resumed = true
            }
            if c.ready() && g.tick < 210 {
                let cmd = Command {
                    dir: if i % 2 == 0 { Vec2::X } else { -Vec2::X },
                    run: true,
                    action: if SIEGE && (i == 0 || i == 2) && g.tick == 24 {
                        3
                    } else {
                        0
                    },
                };
                g.step(cmd, &p)?;
                if g.tick == 19 {
                    g.pos.y += 0.35
                }
                c.record(cmd, g)?;
            }
            let msg = c.build()?;
            if (n + i) % 11 == 0 {
                lost += 1;
                continue;
            }
            if (n + i) % 19 == 0 {
                let newer = c.build()?;
                c.socket.send(&newer)?;
                late += 1
            }
            c.socket.send(&msg)?;
            if (n + i) % 17 == 0 {
                c.socket.send(&msg)?;
                repeated += 1
            }
        }
        if party.len() == CLIENTS
            && party.iter().all(|(c, g)| {
                c.history.through() == 210
                    && g.tick == 210
                    && c.peers.len() == 16
                    && c.peers.iter().all(|q| q.x * g.pos.x > 0.)
            })
        {
            repaired += party.iter().map(|v| v.0.corrected).sum::<usize>();
            ensure!(
                repaired >= CLIENTS
                    && (!SIEGE || linked.len() == 2)
                    && resumed
                    && party.iter().all(|(_, g)| g.pos.y == -9.),
                "correction or resume failed"
            );
            println!(
                "{}",
                serde_json::json!({"clients":CLIENTS,"late_joins":LATE,"encrypted":SIEGE,"linked":linked.len(),"through":210,"resumed":resumed,"corrections":repaired,"dropped":lost,"duplicated":repeated,"reordered":late,"near":16,"elapsed":start.elapsed().as_secs_f32()})
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25))
    }
    anyhow::bail!("party did not converge")
}
#[test]
fn rejects_changed_message_and_key() {
    let mut k = Wire::Signed(hmac::Key::new(hmac::HMAC_SHA256, b"test"));
    let mut bytes = packet(&mut k, &17u64).unwrap();
    assert!(
        decode::<u64>(
            &Wire::Signed(hmac::Key::new(hmac::HMAC_SHA256, b"other")),
            &bytes
        )
        .is_none()
    );
    bytes[0] ^= 1;
    assert!(decode::<u64>(&k, &bytes).is_none())
}
