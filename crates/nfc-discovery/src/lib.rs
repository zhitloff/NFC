//! LAN peer discovery over UDP multicast.
//!
//! Wire format is a JSON [`Announcement`] sent to `224.0.0.167:53317`
//! (configurable). The scheme mirrors LocalSend:
//!
//! * a device sends `announce: true` on startup and gets replies with
//!   `announce: false`;
//! * heartbeats are `announce: false`, so nobody replies to them and the
//!   message count stays linear;
//! * peers not heard from within [`DiscoveryConfig::ttl`] are dropped.
//!
//! Multi-homed hosts are the norm (Wi-Fi + Ethernet + VPN), and the kernel's
//! default multicast route only covers one of them. The group is therefore
//! joined on every IPv4 interface, each announcement is sent out of every
//! interface, and a copy goes to the subnet's directed broadcast address for
//! networks that filter multicast. Replies are also unicast back to the
//! soliciting address, because multicast is sometimes dropped in one direction
//! only.
//!
//! On platforms where raw multicast is unavailable (notably iOS without the
//! multicast entitlement) the same [`Announcement`] type can be fed by a
//! Bonjour/NSD adapter later; everything above this module only sees events.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use if_addrs::{get_if_addrs, IfAddr};
use nfc_protocol::{Announcement, DeviceInfo, DEFAULT_MULTICAST, DEFAULT_PORT};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio::time::{interval, MissedTickBehavior};

const MAX_DATAGRAM: usize = 16 * 1024;

/// Tunables for the multicast discovery loop.
#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    pub port: u16,
    pub multicast: Ipv4Addr,
    /// Heartbeat period.
    pub interval: Duration,
    /// How long a peer may stay silent before it is dropped.
    pub ttl: Duration,
    /// Number of solicitation packets sent on startup (UDP is lossy).
    pub startup_burst: u32,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            multicast: DEFAULT_MULTICAST.parse().expect("valid multicast address"),
            interval: Duration::from_secs(8),
            ttl: Duration::from_secs(30),
            startup_burst: 3,
        }
    }
}

/// A peer seen on the network.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredDevice {
    pub info: DeviceInfo,
    pub addresses: Vec<IpAddr>,
    /// Milliseconds since the Unix epoch, local clock.
    pub last_seen: u64,
}

#[derive(Debug, Clone)]
pub enum DiscoveryEvent {
    Found(DiscoveredDevice),
    Lost { fingerprint: String },
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Running discovery service. Dropping it does not stop the task; call
/// [`Discovery::stop`].
pub struct Discovery {
    devices: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    events: broadcast::Sender<DiscoveryEvent>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Discovery {
    /// Bind the multicast socket and start announcing `me`.
    pub async fn start(me: DeviceInfo, config: DiscoveryConfig) -> io::Result<Self> {
        let (socket, control, egress) = bind_multicast(config.port, config.multicast)?;
        tracing::info!(
            port = config.port,
            interfaces = ?egress.interfaces,
            broadcasts = ?egress.broadcasts,
            "discovery sockets bound"
        );
        let devices = Arc::new(Mutex::new(HashMap::new()));
        let events = broadcast::channel(256).0;
        let (stop_tx, mut stop_rx) = watch::channel(false);

        let state = Arc::clone(&devices);
        let emitter = events.clone();
        let destination = SocketAddr::V4(SocketAddrV4::new(config.multicast, config.port));
        let own_fingerprint = me.fingerprint.clone();

        let task = tokio::spawn(async move {
            let mut ticker = interval(config.interval);
            ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut buffer = vec![0u8; MAX_DATAGRAM];

            // Startup burst: solicit replies from everyone already online.
            for _ in 0..config.startup_burst.max(1) {
                send_announcement(&socket, &control, &egress, destination, &me, true, None).await;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }

            loop {
                tokio::select! {
                    _ = stop_rx.changed() => {
                        send_announcement(&socket, &control, &egress, destination, &me, false, None)
                            .await;
                        break;
                    }
                    received = socket.recv_from(&mut buffer) => {
                        let Ok((len, from)) = received else { continue };
                        let Ok(text) = std::str::from_utf8(&buffer[..len]) else { continue };
                        let Ok(announcement) = serde_json::from_str::<Announcement>(text) else { continue };
                        let info = announcement.info;
                        if info.fingerprint == own_fingerprint {
                            continue;
                        }

                        if announcement.goodbye {
                            remove_device(&state, &emitter, &info.fingerprint);
                            continue;
                        }

                        let device = DiscoveredDevice {
                            addresses: vec![from.ip()],
                            last_seen: now_ms(),
                            info: info.clone(),
                        };
                        let mut updated: Option<DiscoveredDevice> = None;
                        let mut inserted: Option<DiscoveredDevice> = None;
                        {
                            let mut guard = state.lock().unwrap();
                            if let Some(existing) = guard.get_mut(&info.fingerprint) {
                                existing.last_seen = device.last_seen;
                                if !existing.addresses.contains(&from.ip()) {
                                    existing.addresses.push(from.ip());
                                }
                                updated = Some(existing.clone());
                            } else {
                                guard.insert(info.fingerprint.clone(), device.clone());
                                inserted = Some(device);
                            }
                        }
                        if let Some(device) = updated {
                            let _ = emitter.send(DiscoveryEvent::Found(device));
                        }
                        if let Some(device) = inserted {
                            tracing::info!(alias = %device.info.alias, addr = %from.ip(), "peer discovered");
                            let _ = emitter.send(DiscoveryEvent::Found(device));
                        }

                        // Only answer solicitations, never replies: keeps the
                        // message count at O(n) instead of O(n^2).
                        if announcement.announce {
                            // Reply over multicast/broadcast and directly to the
                            // soliciting address: unicast survives networks that
                            // drop multicast in one direction.
                            send_announcement(
                                &socket,
                                &control,
                                &egress,
                                destination,
                                &me,
                                false,
                                Some(from),
                            )
                            .await;
                        }
                    }
                    _ = ticker.tick() => {
                        send_announcement(&socket, &control, &egress, destination, &me, false, None)
                            .await;
                        expire_devices(&state, &emitter, config.ttl);
                    }
                }
            }
        });

        Ok(Self {
            devices,
            events,
            stop: stop_tx,
            task,
        })
    }

    /// Current peer table, excluding ourselves.
    pub fn snapshot(&self) -> Vec<DiscoveredDevice> {
        let guard = self.devices.lock().unwrap();
        let mut list: Vec<_> = guard.values().cloned().collect();
        list.sort_by(|a, b| {
            a.info
                .alias
                .to_lowercase()
                .cmp(&b.info.alias.to_lowercase())
        });
        list
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DiscoveryEvent> {
        self.events.subscribe()
    }

    /// Ask the loop to say goodbye and stop.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
        self.task.abort();
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Send one announcement out of every interface.
///
/// A host commonly has several active IPv4 addresses (Wi-Fi, Ethernet, VPN).
/// The default multicast route only covers one of them, so a peer reachable via
/// any other interface would never hear us. Selecting the egress interface per
/// datagram keeps discovery working on multi-homed machines. A copy is also
/// broadcast on each subnet, which works on networks that filter multicast.
async fn send_announcement(
    socket: &UdpSocket,
    control: &Socket,
    egress: &Egress,
    destination: SocketAddr,
    me: &DeviceInfo,
    announce: bool,
    direct: Option<SocketAddr>,
) {
    let message = Announcement {
        info: me.clone(),
        announce,
        goodbye: false,
    };
    let bytes = match serde_json::to_vec(&message) {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::warn!(%err, "failed to encode announcement");
            return;
        }
    };

    if egress.interfaces.is_empty() {
        // Interface enumeration unavailable: let the kernel pick.
        send_datagram(socket, destination, &bytes).await;
    } else {
        for interface in &egress.interfaces {
            // The control socket is a duplicate descriptor of `socket`, so the
            // option applies to the socket Tokio actually sends from.
            if let Err(err) = control.set_multicast_if_v4(interface) {
                tracing::debug!(%err, %interface, "failed to select multicast interface");
                continue;
            }
            send_datagram(socket, destination, &bytes).await;
        }
    }

    for broadcast in &egress.broadcasts {
        let target = SocketAddr::V4(SocketAddrV4::new(*broadcast, egress.port));
        send_datagram(socket, target, &bytes).await;
    }

    if let Some(peer) = direct {
        send_datagram(socket, peer, &bytes).await;
    }
}

async fn send_datagram(socket: &UdpSocket, destination: SocketAddr, bytes: &[u8]) {
    if let Err(err) = socket.send_to(bytes, destination).await {
        tracing::debug!(%err, "failed to send announcement");
    }
}

fn remove_device(
    state: &Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    events: &broadcast::Sender<DiscoveryEvent>,
    fingerprint: &str,
) {
    if state.lock().unwrap().remove(fingerprint).is_some() {
        let _ = events.send(DiscoveryEvent::Lost {
            fingerprint: fingerprint.to_string(),
        });
    }
}

fn expire_devices(
    state: &Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    events: &broadcast::Sender<DiscoveryEvent>,
    ttl: Duration,
) {
    let cutoff = now_ms().saturating_sub(ttl.as_millis() as u64);
    let mut expired = Vec::new();
    {
        let mut guard = state.lock().unwrap();
        guard.retain(|fingerprint, device| {
            let keep = device.last_seen >= cutoff;
            if !keep {
                expired.push(fingerprint.clone());
            }
            keep
        });
    }
    for fingerprint in expired {
        tracing::info!(%fingerprint, "peer timed out");
        let _ = events.send(DiscoveryEvent::Lost { fingerprint });
    }
}

/// One usable IPv4 interface, reduced to what discovery needs.
#[derive(Debug, Clone, Copy)]
struct Interface {
    ip: Ipv4Addr,
    broadcast: Option<Ipv4Addr>,
}

/// Where announcements are sent from.
#[derive(Debug, Clone, Default)]
struct Egress {
    /// Local addresses used as the multicast egress interface, one per NIC.
    interfaces: Vec<Ipv4Addr>,
    /// Directed broadcast addresses, one per subnet.
    broadcasts: Vec<Ipv4Addr>,
    port: u16,
}

/// Bind the shared receive socket and join the group on every IPv4 interface.
///
/// Returns the Tokio socket, a duplicate descriptor used to switch the egress
/// interface per datagram, and the list of interfaces. Joining on all
/// interfaces (rather than `INADDR_ANY`, which picks only the default one) is
/// what makes discovery work when the peer is reachable via Wi-Fi while the
/// default route is Ethernet, or vice versa.
fn bind_multicast(port: u16, multicast: Ipv4Addr) -> io::Result<(UdpSocket, Socket, Egress)> {
    let interfaces = ipv4_interfaces();
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Allows several instances on one machine (and on Windows) to share the
    // port, which makes local testing possible.
    socket.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    socket.set_reuse_port(true)?;
    socket.set_nonblocking(true)?;
    socket.set_broadcast(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;

    // Fall back to the kernel's default interface when enumeration is not
    // available (for example in restricted sandboxes).
    if interfaces.is_empty() {
        socket.join_multicast_v4(&multicast, &Ipv4Addr::UNSPECIFIED)?;
    } else {
        for interface in &interfaces {
            if let Err(err) = socket.join_multicast_v4(&multicast, &interface.ip) {
                tracing::warn!(%err, ip = %interface.ip, "failed to join multicast group");
            }
        }
    }

    socket.set_multicast_loop_v4(true)?;
    socket.set_multicast_ttl_v4(1)?;

    let mut broadcasts: Vec<Ipv4Addr> = interfaces
        .iter()
        .filter_map(|interface| interface.broadcast)
        .filter(|address| !address.is_unspecified() && !address.is_loopback())
        .collect();
    broadcasts.sort();
    broadcasts.dedup();

    let egress = Egress {
        interfaces: interfaces.iter().map(|interface| interface.ip).collect(),
        broadcasts,
        port,
    };

    let control = socket.try_clone()?;
    let std_socket: std::net::UdpSocket = socket.into();
    let socket = UdpSocket::from_std(std_socket)?;
    Ok((socket, control, egress))
}

/// All non-loopback, non-link-local IPv4 interfaces this host currently has.
fn ipv4_interfaces() -> Vec<Interface> {
    let mut interfaces: Vec<Interface> = match get_if_addrs() {
        Ok(interfaces) => interfaces
            .into_iter()
            .filter_map(|interface| match interface.addr {
                IfAddr::V4(address)
                    if !address.ip.is_loopback()
                        && !address.ip.is_unspecified()
                        && !address.ip.is_link_local() =>
                {
                    Some(Interface {
                        ip: address.ip,
                        broadcast: address.broadcast,
                    })
                }
                _ => None,
            })
            .collect(),
        Err(err) => {
            tracing::warn!(%err, "failed to enumerate network interfaces");
            Vec::new()
        }
    };
    interfaces.sort_by_key(|interface| interface.ip);
    interfaces.dedup_by_key(|interface| interface.ip);
    interfaces
}
