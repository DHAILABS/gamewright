//! cargo run -p gw-replica --example bridge_session
//! A local server process owns a bridge. The first traveller loses a reply,
//! reconnects from a new UDP port and observes a second traveller's action.
use gw_replica::{
    session::{Client, Server},
    transport::{LIMIT, Peer},
};
use std::{
    io::{self, BufRead, Write},
    net::{SocketAddr, UdpSocket},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn host(ports: &[String]) -> io::Result<()> {
    let socket = UdpSocket::bind("127.0.0.1:0")?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    let peers: Vec<SocketAddr> = ports.iter().map(|x| x.parse().unwrap()).collect();
    let mut server = Server::new([0, 1], vec![0, 0]).unwrap();
    println!("{}", socket.local_addr()?);
    io::stdout().flush()?;
    let mut buf = [0; LIMIT + 1];
    let mut lost = false;
    loop {
        let (n, addr) = socket.recv_from(&mut buf)?;
        // The test provisioned two ports for player zero before spawning this host.
        let Some(slot) = peers.iter().position(|x| *x == addr) else {
            continue;
        };
        if slot == 2 && &buf[..n] == b"finished" {
            assert_eq!(server.snapshot(), (3, &[2, 1][..]));
            return Ok(());
        }
        let player = usize::from(slot == 2);
        let Some(bytes) = server.reply(&player, &buf[..n], |state, command| {
            if command != b"step" || state[player] >= 2 {
                return None;
            }
            let mut next = state.to_vec();
            next[player] += 1;
            Some(next)
        }) else {
            continue;
        };
        if server.snapshot().0 == 1 && !lost {
            lost = true;
            continue;
        }
        socket.send_to(&bytes, addr)?;
    }
}

fn exchange(start: Instant, client: &mut Client, peer: &Peer) -> io::Result<Vec<u8>> {
    let mut last = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(data) = client.poll(start.elapsed().as_millis() as u64, 25) {
            peer.send(&data)?;
            last = data;
        }
        while let Some(answer) = peer.receive()? {
            if client.accept(&answer) {
                return Ok(last);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err(io::ErrorKind::TimedOut.into())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--host") {
        return host(&args[1..]);
    }
    let mut sockets = Vec::new();
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--host");
    for _ in 0..3 {
        let s = UdpSocket::bind("127.0.0.1:0")?;
        cmd.arg(s.local_addr()?.to_string());
        sockets.push(s);
    }
    let mut child = cmd.stdout(Stdio::piped()).spawn()?;
    let mut endpoint = String::new();
    io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut endpoint)?;
    let mut peers = Vec::new();
    for s in sockets {
        s.connect(endpoint.trim())?;
        peers.push(Peer::connected(s)?);
    }
    let start = Instant::now();
    let mut a = Client::new(1, 4).unwrap();
    let mut b = Client::new(1, 4).unwrap();
    exchange(start, &mut a, &peers[0])?;
    exchange(start, &mut b, &peers[2])?;
    a.queue(b"step").unwrap();
    let delayed = exchange(start, &mut a, &peers[0])?;
    peers[0].send(&delayed)?;
    a.queue(b"step").unwrap();
    let stale = a.poll(2_000_000, 25).unwrap();
    assert!(a.reconnect());
    exchange(start, &mut a, &peers[1])?;
    assert_eq!(a.snapshot(), Some((1, &[1, 0][..])));
    peers[0].send(&stale)?;
    b.queue(b"step").unwrap();
    exchange(start, &mut b, &peers[2])?;
    a.queue(b"step").unwrap();
    exchange(start, &mut a, &peers[1])?;
    exchange(start, &mut b, &peers[2])?;
    assert_eq!(a.snapshot(), Some((3, &[2, 1][..])));
    assert_eq!(a.snapshot(), b.snapshot());
    peers[2].send(b"finished")?;
    assert!(child.wait()?.success());
    println!(
        "Two clients converged at revision 3 after loss, duplication, port change and stale input."
    );
    Ok(())
}
