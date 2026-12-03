use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::process::{exit, Command};
use std::time::{Duration, Instant};
use std::{env, fs, thread};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use tiny_http::{Header, Method, Response, Server};

const AP: &str = "auto-wifi-ap";
const DNS_CONF: &str = "/etc/NetworkManager/dnsmasq-shared.d/auto-wifi.conf";
const PAGE: &str = include_str!("portal.html");
const IDLE_RETRY: Duration = Duration::from_secs(300);
const BIN: &str = "/usr/local/bin/auto-wifi";
const UNIT_PATH: &str = "/etc/systemd/system/auto-wifi.service";
const UNIT: &str = include_str!("../debian/auto-wifi.service");
const LED_SCRIPT: &str = "/usr/local/lib/auto-wifi/led.sh";
const LED: &str = include_str!("../led.sh");

/// Runs nmcli; Some(stdout) on success. Args are never logged because they can hold the password.
fn nmcli(args: &[&str]) -> Option<String> {
    let out = Command::new("nmcli").args(args).output().ok()?;
    if !out.status.success() {
        eprintln!("nmcli {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim());
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn online() -> bool {
    nmcli(&["-t", "-f", "TYPE,STATE,CONNECTION", "dev"]).is_some_and(|s| is_online(&s))
}

/// Any ethernet or wifi device fully connected to something other than our own hotspot.
fn is_online(dev_list: &str) -> bool {
    dev_list.lines().map(split_escaped).any(|f| {
        f.len() >= 3 && (f[0] == "ethernet" || f[0] == "wifi") && f[1] == "connected" && f[2] != AP
    })
}

/// "Pi-Setup-AB12" -> "pi-setup-ab12", usable as an mDNS host label.
fn mdns_name(ssid: &str) -> String {
    ssid.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Pi-Setup-XXXX from the end of the Wi-Fi MAC, so nearby Pis get different names.
fn default_ssid() -> String {
    match fs::read_to_string("/sys/class/net/wlan0/address") {
        Ok(mac) => {
            let hex = mac.trim().replace(':', "").to_uppercase();
            format!("Pi-Setup-{}", &hex[hex.len().saturating_sub(4)..])
        }
        Err(_) => "Pi-Setup".into(),
    }
}

/// Splits an `nmcli -t` line on unescaped ':' (nmcli writes '\:' and '\\' inside values).
fn split_escaped(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => fields.last_mut().unwrap().extend(chars.next()),
            ':' => fields.push(String::new()),
            _ => fields.last_mut().unwrap().push(c),
        }
    }
    fields
}

/// Parses `nmcli -t -f SSID,SIGNAL dev wifi list` into (ssid, signal), strongest first, one per name.
fn parse_scan(text: &str) -> Vec<(String, u32)> {
    let mut nets: Vec<(String, u32)> = Vec::new();
    for f in text.lines().map(split_escaped) {
        if f.len() < 2 || f[0].is_empty() {
            continue;
        }
        let signal = f[1].parse().unwrap_or(0);
        match nets.iter_mut().find(|n| n.0 == f[0]) {
            Some(n) => n.1 = n.1.max(signal),
            None => nets.push((f[0].clone(), signal)),
        }
    }
    nets.sort_by(|a, b| b.1.cmp(&a.1));
    nets
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn options_html(nets: &[(String, u32)]) -> String {
    if nets.is_empty() {
        return r#"<option value="">No networks found. Restart the Pi to look again.</option>"#.into();
    }
    nets.iter()
        .map(|(ssid, sig)| {
            let strength = if *sig >= 70 { "strong signal" } else if *sig >= 40 { "good signal" } else { "weak signal" };
            format!(r#"<option value="{0}">{0} ({strength})</option>"#, esc(ssid))
        })
        .collect()
}

struct Cfg {
    timeout: Duration,
    ssid: String,
    password: Option<String>,
    callback: Option<String>,
}

/// Runs the --callback script with HOTSPOT / CONNECTING / CONNECTED on each state change.
struct Notifier {
    callback: Option<String>,
    last: &'static str,
}

impl Notifier {
    fn set(&mut self, state: &'static str) {
        if self.last == state {
            return;
        }
        self.last = state;
        println!("state {state}");
        if let Some(cb) = self.callback.clone() {
            // own thread so a slow or hung script can't stall the daemon
            thread::spawn(move || {
                if let Err(e) = Command::new(&cb).arg(state).status() {
                    eprintln!("callback {cb}: {e}");
                }
            });
        }
    }
}

fn portal_page() -> String {
    // Scan with the hotspot down: the radio can't scan while it's acting as a hotspot.
    nmcli(&["radio", "wifi", "on"]);
    let scan = nmcli(&["-t", "-f", "SSID,SIGNAL", "dev", "wifi", "list", "--rescan", "yes"]).unwrap_or_default();
    PAGE.replace("{{OPTIONS}}", &options_html(&parse_scan(&scan)))
}

fn start_ap(cfg: &Cfg) {
    stop_ap();
    // Make the hotspot's DNS answer every name with the Pi, so phones pop up the sign-in page.
    let _ = fs::create_dir_all("/etc/NetworkManager/dnsmasq-shared.d");
    if let Err(e) = fs::write(DNS_CONF, "address=/#/10.42.0.1\n") {
        eprintln!("could not write {DNS_CONF}: {e}");
    }
    let mut args = vec![
        "con", "add", "type", "wifi", "ifname", "wlan0", "con-name", AP, "autoconnect", "no", "ssid", &cfg.ssid,
        "802-11-wireless.mode", "ap", "802-11-wireless.band", "bg", "ipv4.method", "shared",
    ];
    if let Some(pw) = &cfg.password {
        args.extend(["wifi-sec.key-mgmt", "wpa-psk", "wifi-sec.psk", pw]);
        // WPA2/CCMP only: Pi hotspots are unreliable with WPA1/TKIP enabled
        args.extend(["wifi-sec.proto", "rsn", "wifi-sec.pairwise", "ccmp", "wifi-sec.group", "ccmp"]);
    }
    nmcli(&args);
    nmcli(&["con", "up", AP]);
}

fn stop_ap() {
    let _ = fs::remove_file(DNS_CONF);
    let _ = Command::new("nmcli").args(["con", "delete", AP]).output(); // fine if it isn't there
}

fn join(ssid: &str, password: &str) -> bool {
    nmcli(&["con", "down", AP]);
    let mut args = vec!["--wait", "30", "dev", "wifi", "connect", ssid, "ifname", "wlan0"];
    if !password.is_empty() {
        args.extend(["password", password]);
    }
    if nmcli(&args).is_some() {
        println!("joined {ssid}");
        return true;
    }
    nmcli(&["con", "delete", "id", ssid]); // drop the half-made profile with the wrong password
    false
}

/// Runs the hotspot and portal until the Pi is online again.
fn run_hotspot(cfg: &Cfg, n: &mut Notifier) {
    let mut page = portal_page();
    println!("starting hotspot {}", cfg.ssid);
    start_ap(cfg);
    n.set("HOTSPOT");

    let server = Server::http("0.0.0.0:80").expect("could not open port 80 (run as root)");
    let html = Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap();
    let mut status = String::from("idle");
    let (mut last_req, mut last_check) = (Instant::now(), Instant::now());
    loop {
        if let Ok(Some(mut req)) = server.recv_timeout(Duration::from_secs(1)) {
            last_req = Instant::now();
            let mut wanted = None;
            let resp = match (req.method(), req.url()) {
                (Method::Get, "/status") => Response::from_string(status.clone()),
                (Method::Post, "/connect") => {
                    let mut body = String::new();
                    let _ = req.as_reader().take(4096).read_to_string(&mut body);
                    let form: HashMap<String, String> = form_urlencoded::parse(body.as_bytes()).into_owned().collect();
                    let net = form.get("ssid").cloned().unwrap_or_default();
                    if net.is_empty() || net.len() > 32 {
                        Response::from_string("no").with_status_code(400)
                    } else {
                        status = "trying".into();
                        wanted = Some((net, form.get("password").cloned().unwrap_or_default()));
                        Response::from_string("ok")
                    }
                }
                // Any other address (phones' "am I online?" checks included) gets the sign-in page.
                _ => Response::from_string(page.clone()).with_header(html.clone()),
            };
            let _ = req.respond(resp);
            // Joining takes the hotspot down, so nobody can reach the page meanwhile; no need for a thread.
            if let Some((net, pw)) = wanted {
                n.set("CONNECTING");
                if join(&net, &pw) {
                    return stop_ap();
                }
                nmcli(&["con", "up", AP]);
                n.set("HOTSPOT");
                status = format!("failed:Couldn't join {net}. Check the password and try again.");
            }
        }
        if last_check.elapsed() >= Duration::from_secs(2) {
            last_check = Instant::now();
            if online() {
                return stop_ap(); // e.g. ethernet plugged in
            }
        }
        // shortcut: blind retry of saved networks when nobody's used the portal for a while; upgrade if the driver can scan in AP mode
        if last_req.elapsed() >= IDLE_RETRY {
            n.set("CONNECTING");
            nmcli(&["con", "down", AP]);
            let t = Instant::now();
            while t.elapsed() < cfg.timeout {
                if online() {
                    return stop_ap();
                }
                thread::sleep(Duration::from_secs(2));
            }
            page = portal_page();
            nmcli(&["con", "up", AP]);
            n.set("HOTSPOT");
            last_req = Instant::now();
        }
    }
}

fn start_mdns(ssid: &str, host: &str) -> Option<ServiceDaemon> {
    let host = format!("{host}.local.");
    let info = ServiceInfo::new("_auto-wifi._tcp.local.", ssid, &host, "", 80, None::<HashMap<String, String>>);
    let daemon = ServiceDaemon::new().and_then(|d| d.register(info?.enable_addr_auto()).map(|_| d));
    match daemon {
        Ok(d) => {
            println!("mDNS name {host}");
            Some(d)
        }
        Err(e) => {
            eprintln!("mDNS unavailable: {e}");
            None
        }
    }
}

/// The bundled unit file with ExecStart running the installed binary with `args`.
fn unit_file(args: &[String]) -> String {
    // systemd quoting: backslash escapes inside double quotes, and % / $ are specifiers
    let quote = |a: &String| format!("\"{}\"", a.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$"));
    let exec: String = std::iter::once(BIN.to_string()).chain(args.iter().map(quote)).collect::<Vec<_>>().join(" ");
    UNIT.lines()
        .map(|l| if l.starts_with("ExecStart=") { format!("ExecStart={exec}\n") } else { format!("{l}\n") })
        .collect()
}

/// Copies this binary to BIN, writes the LED script and the systemd unit with `args`, then enables and (re)starts it.
fn install(args: &[String]) -> io::Result<()> {
    let exe = env::current_exe()?;
    if exe != std::path::Path::new(BIN) {
        // copy then rename, so reinstalling over a running binary doesn't fail with "text file busy"
        fs::copy(&exe, format!("{BIN}.new"))?;
        fs::rename(format!("{BIN}.new"), BIN)?;
    }
    fs::create_dir_all("/usr/local/lib/auto-wifi")?;
    fs::write(LED_SCRIPT, LED)?;
    fs::set_permissions(LED_SCRIPT, fs::Permissions::from_mode(0o755))?;
    let mut args = args.to_vec();
    if !args.iter().any(|a| a == "--callback") {
        args.extend(["--callback".into(), LED_SCRIPT.into()]);
    }
    let _ = fs::remove_file(UNIT_PATH);
    // root-only: the unit may hold the hotspot password
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(UNIT_PATH)?.write_all(unit_file(&args).as_bytes())?;
    for cmd in [&["daemon-reload"][..], &["enable", "auto-wifi"], &["restart", "auto-wifi"]] {
        if !Command::new("systemctl").args(cmd).status()?.success() {
            return Err(io::Error::other(format!("systemctl {} failed", cmd.join(" "))));
        }
    }
    Ok(())
}

fn main() {
    let usage = "usage: auto-wifi [--install] [--timeout SECS] [--ssid NAME] [--password PW] [--callback SCRIPT]";
    let mut cfg = Cfg { timeout: Duration::from_secs(30), ssid: String::new(), password: None, callback: None };
    let (mut do_install, mut forward) = (false, Vec::new());
    let mut args = env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--install" {
            do_install = true;
            continue;
        }
        let val = args.next().unwrap_or_else(|| {
            eprintln!("{usage}");
            exit(2)
        });
        forward.extend([a.clone(), val.clone()]);
        match a.as_str() {
            "--timeout" => cfg.timeout = Duration::from_secs(val.parse().expect("--timeout needs a number of seconds")),
            "--ssid" => cfg.ssid = val,
            "--password" => cfg.password = Some(val),
            "--callback" => cfg.callback = Some(val),
            _ => {
                eprintln!("{usage}");
                exit(2);
            }
        }
    }
    if cfg.password.as_ref().is_some_and(|p| !p.is_ascii() || !(8..=63).contains(&p.len())) {
        eprintln!("--password must be 8-63 ASCII characters (WPA2 rule)");
        exit(2);
    }
    if do_install {
        // /proc/self is owned by our uid; if not root, re-run ourselves under sudo, which asks for a password if needed
        if fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0) != 0 {
            let exe = env::current_exe().expect("could not find this binary's path");
            match Command::new("sudo").arg(exe).args(env::args().skip(1)).status() {
                Ok(st) => exit(st.code().unwrap_or(1)),
                Err(e) => {
                    eprintln!("could not run sudo: {e}");
                    exit(1);
                }
            }
        }
        if let Err(e) = install(&forward) {
            eprintln!("install failed: {e}");
            exit(1);
        }
        return println!("installed {BIN} and {LED_SCRIPT}, and enabled the auto-wifi service");
    }
    // the -XXXX code keeps nearby hotspots apart; once on one, a plain pi-setup.local is enough.
    // Only advertised while the hotspot is up, so units sharing a normal network don't clash (avahi covers that).
    let host = if cfg.ssid.is_empty() { "pi-setup".to_string() } else { mdns_name(&cfg.ssid) };
    if cfg.ssid.is_empty() {
        cfg.ssid = default_ssid();
    }
    stop_ap(); // left behind if we were killed last time

    let mut n = Notifier { callback: cfg.callback.clone(), last: "" };
    let mut offline_since = Instant::now();
    loop {
        if online() {
            n.set("CONNECTED");
            offline_since = Instant::now();
        } else if offline_since.elapsed() >= cfg.timeout {
            println!("no connection for {}s", cfg.timeout.as_secs());
            let mdns = start_mdns(&cfg.ssid, &host);
            run_hotspot(&cfg, &mut n);
            if let Some(d) = mdns {
                let _ = d.shutdown();
            }
            offline_since = Instant::now();
        }
        thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_parsing() {
        let out = "Home\\:Net:40\nCafe:80\n:90\nHome\\:Net:65\nBack\\\\slash:10\n";
        assert_eq!(
            parse_scan(out),
            vec![("Cafe".into(), 80), ("Home:Net".into(), 65), ("Back\\slash".into(), 10)]
        );
    }

    #[test]
    fn online_detection() {
        assert!(is_online("ethernet:connected:Wired connection 1\nwifi:disconnected:\n"));
        assert!(!is_online("wifi:connected:auto-wifi-ap\nethernet:unavailable:\nloopback:connected (externally):lo\n"));
        assert!(!is_online("wifi:connecting (getting IP configuration):Home\n"));
        assert!(is_online("wifi:connected:My\\:Net\n"));
    }

    #[test]
    fn mdns_names() {
        assert_eq!(mdns_name("Pi-Setup-AB12"), "pi-setup-ab12");
        assert_eq!(mdns_name("My Robot!"), "my-robot-");
    }

    #[test]
    fn unit_exec_line() {
        let unit = unit_file(&["--password".into(), r#"a "b" 50%$\"#.into()]);
        assert!(unit.contains(r#"ExecStart=/usr/local/bin/auto-wifi "--password" "a \"b\" 50%%$$\\""#), "{unit}");
        assert!(unit.contains("ExecStopPost=") && unit.ends_with("WantedBy=multi-user.target\n"));
    }

    #[test]
    fn escapes_html() {
        assert_eq!(esc(r#"<a href="x">&'"#), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;");
    }
}
