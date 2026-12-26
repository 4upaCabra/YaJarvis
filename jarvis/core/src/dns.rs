//! DNS из панели. На Linux-колонках управляем источником конфига штатного
//! Unbound (`/data/unbound.conf.head`, который читает dhcpcd-хук), на Android —
//! netd текущей Wi-Fi сети. `/etc/resolv.conf` на Linux не трогаем.

use std::net::IpAddr;

pub const MAX_SERVERS: usize = 3;

const HEAD_MARKER: &str = "# jarvis-dns: managed-head";
const DUMMY_ZONE: &str = "jarvis-dns-unused.invalid.";
#[cfg(target_os = "linux")]
const UNBOUND_CONF: &str = "/etc/unbound/unbound.conf";
#[cfg(target_os = "linux")]
const UNBOUND_HEAD: &str = "/data/unbound.conf.head";
#[cfg(target_os = "linux")]
const UNBOUND_HEAD_DEFAULT: &str = "/usr/share/unbound/unbound.conf.head";
#[cfg(target_os = "linux")]
const UNBOUND_INIT: &str = "/etc/init.d/S70unbound";
#[cfg(target_os = "linux")]
const HOOK_DIRS: &[&str] = &[
    "/lib/dhcpcd/dhcpcd-hooks",
    "/usr/lib/dhcpcd/dhcpcd-hooks",
    "/usr/libexec/dhcpcd-hooks",
];
#[cfg(target_os = "linux")]
const CA_BUNDLES: &[&str] = &[
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/ssl/cert.pem",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ca-certificates/extracted/tls-ca-bundle.pem",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Dhcp,
    Custom,
}

impl Mode {
    pub fn parse(s: &str) -> Mode {
        match s.trim().to_ascii_lowercase().as_str() {
            "dhcp" => Mode::Dhcp,
            "custom" => Mode::Custom,
            _ => Mode::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Dhcp => "dhcp",
            Mode::Custom => "custom",
        }
    }

    /// Пустой режим у старых настроек: непустые серверы означают custom.
    pub fn effective(mode: &str, servers_text: &str) -> Mode {
        if mode.trim().is_empty() {
            if servers_text.trim().is_empty() {
                Mode::Auto
            } else {
                Mode::Custom
            }
        } else {
            Mode::parse(mode)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub ip: IpAddr,
    /// Some(имя) — DoT через `tls://IP#имя`; None — обычный DNS по IP.
    pub tls_name: Option<String>,
}

impl Entry {
    fn is_tls(&self) -> bool {
        self.tls_name.is_some()
    }
}

fn valid_host(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

fn parse_entry(token: &str) -> Result<Entry, String> {
    if let Some(rest) = token.strip_prefix("tls://") {
        let (ip_part, name) = rest
            .split_once('#')
            .ok_or_else(|| "Для DoT укажите имя сервера: tls://1.1.1.1#cloudflare-dns.com".to_string())?;
        let ip: IpAddr = ip_part
            .parse()
            .map_err(|_| format!("«{token}» — не IP-адрес. Пример: tls://1.1.1.1#cloudflare-dns.com"))?;
        let name = name.trim().trim_end_matches('.').to_ascii_lowercase();
        if !valid_host(&name) {
            return Err(format!("«{token}» — некорректное имя сервера для проверки сертификата"));
        }
        Ok(Entry { ip, tls_name: Some(name) })
    } else {
        let ip: IpAddr = token
            .parse()
            .map_err(|_| format!("«{token}» — не IP-адрес. Пример: 1.1.1.1, 8.8.8.8"))?;
        Ok(Entry { ip, tls_name: None })
    }
}

fn entry_text(e: &Entry) -> String {
    match &e.tls_name {
        Some(name) => format!("tls://{}#{name}", e.ip),
        None => e.ip.to_string(),
    }
}

/// Проверяет и приводит список серверов к виду «1.1.1.1, tls://1.1.1.1#name».
pub fn normalize_text(text: &str) -> Result<String, String> {
    let mut out: Vec<Entry> = Vec::new();
    for word in text.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()) {
        let entry = parse_entry(word)?;
        if let Some(first) = out.first() {
            if first.is_tls() != entry.is_tls() {
                return Err("Нельзя смешивать обычные IP и tls:// в одном списке".into());
            }
        }
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    if out.len() > MAX_SERVERS {
        return Err(format!("Можно указать не больше {MAX_SERVERS} DNS-серверов"));
    }
    Ok(out.iter().map(entry_text).collect::<Vec<_>>().join(", "))
}

pub fn servers(text: &str) -> Vec<Entry> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .filter_map(|w| parse_entry(w).ok())
        .fold(Vec::new(), |mut out, entry| {
            if !out.contains(&entry) {
                out.push(entry);
            }
            out
        })
}

pub fn info() -> serde_json::Value {
    #[cfg(target_os = "android")]
    {
        return serde_json::json!({"backend": "android", "dot": false});
    }
    #[cfg(target_os = "linux")]
    {
        use std::sync::OnceLock;
        static INFO: OnceLock<serde_json::Value> = OnceLock::new();
        return INFO
            .get_or_init(|| {
                let unbound = unbound_available();
                serde_json::json!({
                    "backend": if unbound { "unbound" } else { "none" },
                    "dot": unbound && ca_bundle().is_some() && unbound_tls_supported(),
                })
            })
            .clone();
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        serde_json::json!({"backend": "none", "dot": false})
    }
}

// ---------- Unbound: разбор и генерация конфига (чистые функции) ----------

fn section_keyword(line: &str) -> Option<String> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    let (k, rest) = t.split_once(':')?;
    let rest = rest.trim();
    if rest.is_empty() || rest.starts_with('#') {
        Some(k.trim().to_ascii_lowercase())
    } else {
        None
    }
}

fn is_section(line: &str) -> bool {
    matches!(
        section_keyword(line).as_deref(),
        Some(
            "server"
                | "remote-control"
                | "stub-zone"
                | "forward-zone"
                | "auth-zone"
                | "view"
                | "python"
                | "dynlib"
                | "dnscrypt"
                | "cachedb"
                | "dnstap"
                | "rpz"
        )
    )
}

fn forward_blocks(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if section_keyword(lines[i]).as_deref() == Some("forward-zone") {
            let start = i;
            i += 1;
            while i < lines.len() && !is_section(lines[i]) {
                i += 1;
            }
            out.push((start, i));
        } else {
            i += 1;
        }
    }
    out
}

fn block_zone_name(lines: &[&str], block: (usize, usize)) -> Option<String> {
    for line in &lines[block.0 + 1..block.1] {
        let t = line.trim();
        let (k, rest) = t.split_once(':')?;
        if k.trim() != "name" {
            continue;
        }
        let v = rest.trim().split_whitespace().next().unwrap_or("");
        let v = v.trim_matches('"').trim_matches('\'').trim_end_matches('.');
        return Some(v.to_ascii_lowercase());
    }
    None
}

fn root_forward_block(lines: &[&str]) -> Option<(usize, usize)> {
    forward_blocks(lines)
        .into_iter()
        .find(|b| block_zone_name(lines, *b).as_deref() == Some(""))
}

fn option_value(line: &str, key: &str) -> Option<String> {
    let t = line.trim();
    let (k, rest) = t.split_once(':')?;
    if k.trim() != key {
        return None;
    }
    rest.split_whitespace().next().map(String::from)
}

fn forward_addrs(block: &[&str]) -> Vec<String> {
    block
        .iter()
        .filter_map(|l| option_value(l, "forward-addr"))
        .collect()
}

fn addr_ip(token: &str) -> Option<String> {
    token
        .split(['@', '#'])
        .next()?
        .parse::<IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

fn cloud_addrs(head: &[&str]) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    if let Some((s, e)) = root_forward_block(head) {
        for tok in forward_addrs(&head[s..e]) {
            if let Some(ip) = addr_ip(&tok) {
                out.insert(ip);
            }
        }
    }
    out
}

fn dhcp_dns(base: &[&str], cloud: &std::collections::BTreeSet<String>) -> Vec<String> {
    let Some((s, e)) = root_forward_block(base) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tok in forward_addrs(&base[s..e]) {
        if let Some(ip) = addr_ip(&tok) {
            if !cloud.contains(&ip) && !out.contains(&ip) {
                out.push(ip);
            }
        }
    }
    out
}

fn parse_saved_dhcp(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Ok(ip) = line.trim().parse::<IpAddr>() else {
            continue;
        };
        let ip = ip.to_string();
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

fn search_domains(resolv: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in resolv.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut words = t.split_whitespace();
        let Some(kind) = words.next() else {
            continue;
        };
        if kind != "search" && kind != "domain" {
            continue;
        }
        for word in words {
            let d = word.trim_matches('"').trim_end_matches('.').to_ascii_lowercase();
            if d.is_empty()
                || d.len() > 253
                || d.starts_with('.')
                || !d.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
            {
                continue;
            }
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

fn existing_zone_names(lines: &[&str]) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for (s, e) in forward_blocks(lines) {
        if let Some(n) = block_zone_name(lines, (s, e)) {
            if !n.is_empty() {
                names.insert(n);
            }
        }
    }
    for block in ["stub-zone", "auth-zone"] {
        let mut i = 0;
        while i < lines.len() {
            if section_keyword(lines[i]).as_deref() == Some(block) {
                let start = i;
                i += 1;
                while i < lines.len() && !is_section(lines[i]) {
                    i += 1;
                }
                if let Some(n) = block_zone_name(lines, (start, i)) {
                    if !n.is_empty() {
                        names.insert(n);
                    }
                }
            } else {
                i += 1;
            }
        }
    }
    for line in lines {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("local-zone:") {
            if let Some(tok) = rest.split_whitespace().next() {
                let n = tok.trim_matches('"').trim_end_matches('.').to_ascii_lowercase();
                if !n.is_empty() {
                    names.insert(n);
                }
            }
        }
    }
    names
}

fn has_head_marker(text: &str) -> bool {
    text.lines().any(|l| l.trim() == HEAD_MARKER)
}

fn forwarder_lines(entries: &[Entry], indent: &str) -> Vec<String> {
    let mut out = Vec::new();
    if entries.first().is_some_and(Entry::is_tls) {
        out.push(format!("{indent}forward-tls-upstream: yes"));
    }
    for e in entries {
        match &e.tls_name {
            Some(name) => out.push(format!("{indent}forward-addr: {}@853#{name}", e.ip)),
            None => out.push(format!("{indent}forward-addr: {}", e.ip)),
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct DhcpState {
    #[serde(default)]
    servers: Vec<String>,
    #[serde(default)]
    domains: Vec<String>,
}

fn parse_domain_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let d = word.trim_matches('"').trim_end_matches('.').to_ascii_lowercase();
        if valid_host(&d) && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

fn parse_ip_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        if let Ok(ip) = word.parse::<IpAddr>() {
            let ip = ip.to_string();
            if !out.contains(&ip) {
                out.push(ip);
            }
        }
    }
    out
}

fn parse_dhcp_env(get: &dyn Fn(&str) -> Option<String>) -> DhcpState {
    let reason = get("reason").unwrap_or_default();
    let v6 = matches!(reason.as_str(), "BOUND6" | "RENEW6" | "REBIND6" | "REBOOT6" | "INFORM6");
    let servers_var = if v6 { "new_dhcp6_name_servers" } else { "new_domain_name_servers" };
    let domains_var = if v6 { "new_dhcp6_domain_search" } else { "new_domain_search" };
    let servers = parse_ip_list(&get(servers_var).unwrap_or_default());
    let mut domains = parse_domain_list(&get(domains_var).unwrap_or_default());
    if !v6 {
        for d in parse_domain_list(&get("new_domain_name").unwrap_or_default()) {
            if !domains.contains(&d) {
                domains.push(d);
            }
        }
    }
    DhcpState { servers, domains }
}

fn merge_dhcp_state(old: DhcpState, new: DhcpState) -> DhcpState {
    DhcpState {
        servers: if new.servers.is_empty() { old.servers } else { new.servers },
        domains: if new.domains.is_empty() { old.domains } else { new.domains },
    }
}

fn parse_dhcp_from_stock(conf: &str, head: &str, resolv: &str) -> DhcpState {
    let conf_lines: Vec<&str> = conf.lines().collect();
    let head_lines: Vec<&str> = head.lines().collect();
    let servers = dhcp_dns(&conf_lines, &cloud_addrs(&head_lines));
    let domains = parse_domain_list(&search_domains(resolv).join(" "));
    DhcpState { servers, domains }
}

fn render_managed_head(
    stock_head: &str,
    mode: Mode,
    entries: &[Entry],
    dhcp: &DhcpState,
    ca: Option<&str>,
) -> Result<String, String> {
    if mode == Mode::Auto {
        return Ok(format!("{}\n", stock_head.trim_end_matches('\n')));
    }
    let stock_lines: Vec<&str> = stock_head
        .lines()
        .filter(|l| l.trim() != HEAD_MARKER && l.trim() != "# jarvis-dns: managed")
        .collect();
    let root = root_forward_block(&stock_lines);
    let mut indent = "    ".to_string();
    if let Some((s, e)) = root {
        if let Some(line) = stock_lines[s + 1..e].iter().find(|l| l.starts_with(' ') || l.starts_with('\t')) {
            let ws: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            if !ws.is_empty() {
                indent = ws;
            }
        }
    }

    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < stock_lines.len() {
        if root.is_some_and(|(s, _)| s == i) {
            i = root.unwrap().1;
            continue;
        }
        out.push(stock_lines[i].to_string());
        i += 1;
    }

    if mode == Mode::Custom {
        if entries.is_empty() {
            return Err("Укажите хотя бы один DNS-сервер".into());
        }
        let first_tls = entries[0].is_tls();
        if entries.iter().any(|e| e.is_tls() != first_tls) {
            return Err("Нельзя смешивать обычные IP и tls:// в одном списке".into());
        }
        if first_tls {
            let ca = ca.ok_or_else(|| "DoT недоступен: не найден CA-сертификат для проверки TLS".to_string())?;
            let has_ca = out.iter().any(|l| {
                let t = l.trim();
                t.starts_with("tls-cert-bundle:")
                    || t.starts_with("tls-system-cert:")
                    || t.starts_with("ssl-cert-bundle:")
            });
            if !has_ca {
                out.push("server:".to_string());
                out.push(format!("{indent}tls-cert-bundle: \"{ca}\""));
            }
        }
        out.push("forward-zone:".to_string());
        out.push(format!("{indent}name: \".\""));
        out.extend(forwarder_lines(entries, &indent));
        if !dhcp.servers.is_empty() {
            let refs: Vec<&str> = out.iter().map(String::as_str).collect();
            let mut existing = existing_zone_names(&refs);
            for domain in &dhcp.domains {
                if !existing.insert(domain.clone()) {
                    continue;
                }
                out.push("forward-zone:".to_string());
                out.push(format!("{indent}name: \"{domain}\""));
                for ip in &dhcp.servers {
                    out.push(format!("{indent}forward-addr: {ip}"));
                }
            }
        }
        // Штатный хук 21-unbound.conf дописывает forward-addr из DHCP в конец
        // последней forward-zone. Прячем их в неиспользуемую зону.
        out.push("forward-zone:".to_string());
        out.push(format!("{indent}name: \"{DUMMY_ZONE}\""));
        out.push(format!("{indent}forward-addr: 192.0.2.1"));
    } else {
        // DHCP-режим: пустая корневая зона, штатный хук сам допишет серверы из DHCP.
        out.push("forward-zone:".to_string());
        out.push(format!("{indent}name: \".\""));
    }
    out.push(HEAD_MARKER.to_string());
    Ok(format!("{}\n", out.join("\n").trim_end_matches('\n')))
}

fn full_conf(head: &str, dhcp: &DhcpState) -> String {
    let mut out = head.trim_end_matches('\n').to_string();
    for ip in &dhcp.servers {
        out.push_str(&format!("\n\tforward-addr: \"{ip}\""));
    }
    out.push('\n');
    out
}

// ---------- Linux: управление /data/unbound.conf.head и штатным Unbound ----------

#[cfg(target_os = "linux")]
fn find_tool(name: &str) -> Option<std::path::PathBuf> {
    const DIRS: &[&str] = &["/usr/sbin", "/sbin", "/usr/bin", "/bin", "/usr/local/sbin", "/usr/local/bin"];
    for d in DIRS {
        let p = std::path::Path::new(d).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for d in path.split(':') {
            if d.is_empty() {
                continue;
            }
            let p = std::path::Path::new(d).join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn unbound_available() -> bool {
    std::path::Path::new(UNBOUND_CONF).is_file()
        || find_tool("unbound").is_some()
        || std::path::Path::new(UNBOUND_INIT).is_file()
}

#[cfg(target_os = "linux")]
fn ca_bundle() -> Option<std::path::PathBuf> {
    CA_BUNDLES
        .iter()
        .map(std::path::PathBuf::from)
        .find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn unbound_tls_supported() -> bool {
    let Some(bin) = find_tool("unbound") else {
        return false;
    };
    let Ok(out) = std::process::Command::new(bin).arg("-V").output() else {
        return false;
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .to_ascii_lowercase();
    text.contains("--with-ssl")
        || text.contains("--with-openssl")
        || text.contains("--with-libtls")
        || text.contains("--with-mbedtls")
}

#[cfg(target_os = "linux")]
fn root_mount_ro() -> bool {
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
        return false;
    };
    mounts.lines().any(|line| {
        let mut cols = line.split_whitespace();
        cols.nth(1) == Some("/") && cols.next().is_some_and(|opts| opts.split(',').any(|o| o == "ro"))
    })
}

#[cfg(target_os = "linux")]
fn command_ok(program: &str, args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Err(format!("{program}: {}", msg.trim()))
    }
}

#[cfg(target_os = "linux")]
fn atomic_write(path: &std::path::Path, data: &[u8], mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().ok_or_else(|| format!("нет каталога для {}", target.display()))?;
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.jarvis-{}", std::process::id()));
    let res = (|| -> Result<(), String> {
        std::fs::write(&tmp, data).map_err(|e| format!("не удалось записать {}: {e}", tmp.display()))?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))
            .map_err(|e| format!("не удалось выставить права: {e}"))?;
        std::fs::rename(&tmp, &target).map_err(|e| format!("не удалось заменить {}: {e}", target.display()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(target_os = "linux")]
fn write_system_file(path: &std::path::Path, data: &[u8], mode: u32) -> Result<(), String> {
    if atomic_write(path, data, mode).is_ok() {
        return Ok(());
    }
    let was_ro = root_mount_ro();
    let mut remounted = false;
    if was_ro {
        command_ok("mount", &["-o", "remount,rw", "/"])?;
        remounted = true;
    }
    let res = atomic_write(path, data, mode);
    let _ = std::process::Command::new("sync").status();
    if remounted {
        let _ = std::process::Command::new("mount").args(["-o", "remount,ro", "/"]).status();
    }
    res
}

#[cfg(target_os = "linux")]
fn lock_dns_dir(data_dir: &std::path::Path) -> Result<std::fs::File, String> {
    use std::os::unix::io::AsRawFd;
    let dir = data_dir.join("dns");
    std::fs::create_dir_all(&dir).map_err(|e| format!("не удалось создать {}: {e}", dir.display()))?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(dir.join("lock"))
        .map_err(|e| format!("не удалось открыть lock DNS: {e}"))?;
    unsafe {
        libc::flock(file.as_raw_fd(), libc::LOCK_EX);
    }
    Ok(file)
}

#[cfg(target_os = "linux")]
fn ioctl_get_flags(path: &std::path::Path) -> Result<libc::c_long, String> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let mut flags: libc::c_long = 0;
    let size = std::mem::size_of::<libc::c_long>() as u32;
    let get = (2u32 << 30) | (size << 16) | ((b'f' as u32) << 8) | 1;
    if unsafe { libc::ioctl(file.as_raw_fd(), get as _, &mut flags) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(flags)
}

#[cfg(target_os = "linux")]
fn ioctl_set_flags(path: &std::path::Path, flags: libc::c_long) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let size = std::mem::size_of::<libc::c_long>() as u32;
    let set = (1u32 << 30) | (size << 16) | ((b'f' as u32) << 8) | 2;
    let mut value = flags;
    if unsafe { libc::ioctl(file.as_raw_fd(), set as _, &mut value) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn is_immutable(path: &std::path::Path) -> bool {
    ioctl_get_flags(path).is_ok_and(|flags| flags & 0x10 != 0)
}

#[cfg(target_os = "linux")]
fn set_immutable(path: &std::path::Path, on: bool) -> Result<(), String> {
    let res = ioctl_get_flags(path).and_then(|flags| {
        let want = if on { flags | 0x10 } else { flags & !0x10 };
        if want == flags {
            Ok(())
        } else {
            ioctl_set_flags(path, want)
        }
    });
    if res.is_ok() {
        return Ok(());
    }
    let flag = if on { "+i" } else { "-i" };
    command_ok("chattr", &[flag, &path.to_string_lossy()])
        .map_err(|e| format!("не удалось изменить immutable на {}: {e}", path.display()))
}

#[cfg(target_os = "linux")]
fn validate_unbound(text: &str, data_dir: &std::path::Path) -> Result<(), String> {
    let Some(check) = find_tool("unbound-checkconf") else {
        log::warn!("DNS: unbound-checkconf не найден, проверка конфига пропущена");
        return Ok(());
    };
    let dir = data_dir.join("dns");
    let _ = std::fs::create_dir_all(&dir);
    let candidate = dir.join(format!("unbound.check.{}.conf", std::process::id()));
    std::fs::write(&candidate, text).map_err(|e| format!("не удалось записать проверочный конфиг: {e}"))?;
    let out = std::process::Command::new(&check).arg(&candidate).output();
    let _ = std::fs::remove_file(&candidate);
    let out = out.map_err(|e| format!("unbound-checkconf: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Err(format!("unbound-checkconf: {}", msg.trim()))
    }
}

#[cfg(target_os = "linux")]
fn reload_unbound() -> Result<(), String> {
    let mut last = String::from("команда перезапуска не найдена");
    if std::path::Path::new(UNBOUND_INIT).is_file() {
        match command_ok("sh", &[UNBOUND_INIT, "restart"]) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
    }
    if let Some(control) = find_tool("unbound-control") {
        match command_ok(control.to_string_lossy().as_ref(), &["reload"]) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
    }
    match command_ok("killall", &["-HUP", "unbound"]) {
        Ok(()) => Ok(()),
        Err(e) => Err(format!("не удалось перезапустить unbound: {last}; {e}")),
    }
}

#[cfg(target_os = "linux")]
fn dhcp_state_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("dns").join("dhcp.json")
}

#[cfg(target_os = "linux")]
fn read_dhcp_state(data_dir: &std::path::Path) -> DhcpState {
    let dir = data_dir.join("dns");
    if let Ok(text) = std::fs::read_to_string(dir.join("dhcp.json")) {
        if let Ok(state) = serde_json::from_str::<DhcpState>(&text) {
            return state;
        }
    }
    if let Ok(text) = std::fs::read_to_string(dir.join("unbound.dhcp")) {
        let servers = parse_saved_dhcp(&text);
        if !servers.is_empty() {
            return DhcpState { servers, domains: Vec::new() };
        }
    }
    DhcpState::default()
}

#[cfg(target_os = "linux")]
fn save_dhcp_state(data_dir: &std::path::Path, state: &DhcpState) -> Result<(), String> {
    let dir = data_dir.join("dns");
    let _ = std::fs::create_dir_all(&dir);
    let data = serde_json::to_vec_pretty(state).map_err(|e| format!("не удалось сохранить DNS из DHCP: {e}"))?;
    atomic_write(&dhcp_state_path(data_dir), &data, 0o600)
}

#[cfg(target_os = "linux")]
fn read_current_head() -> (String, bool) {
    if let Ok(text) = std::fs::read_to_string(UNBOUND_HEAD) {
        (text, true)
    } else {
        (std::fs::read_to_string(UNBOUND_HEAD_DEFAULT).unwrap_or_default(), false)
    }
}

#[cfg(target_os = "linux")]
struct HeadSnapshot {
    existed: bool,
    text: String,
    immutable: bool,
}

#[cfg(target_os = "linux")]
fn rollback_linux(
    data_dir: &std::path::Path,
    head_path: &std::path::Path,
    prev_head: &HeadSnapshot,
    prev_stock: Option<&str>,
    prev_dhcp: Option<&[u8]>,
) {
    if head_path.exists() && is_immutable(head_path) {
        let _ = set_immutable(head_path, false);
    }
    if prev_head.existed {
        let _ = write_system_file(head_path, prev_head.text.as_bytes(), 0o644);
        if prev_head.immutable {
            let _ = set_immutable(head_path, true);
        }
    } else {
        let _ = std::fs::remove_file(head_path);
    }
    let stock_path = data_dir.join("dns").join("unbound.conf.head.stock");
    match prev_stock {
        Some(s) => {
            let _ = atomic_write(&stock_path, s.as_bytes(), 0o600);
        }
        None => {
            let _ = std::fs::remove_file(&stock_path);
        }
    }
    let dhcp_path = dhcp_state_path(data_dir);
    match prev_dhcp {
        Some(b) => {
            let _ = atomic_write(&dhcp_path, b, 0o600);
        }
        None => {
            let _ = std::fs::remove_file(&dhcp_path);
        }
    }
}

#[cfg(target_os = "linux")]
fn sync_unbound(data_dir: &std::path::Path, mode: Mode, entries: &[Entry]) -> Result<(), String> {
    ensure_hook(data_dir);
    let _lock = lock_dns_dir(data_dir)?;
    let conf_path = std::path::Path::new(UNBOUND_CONF);
    if !conf_path.is_file() {
        if mode == Mode::Auto {
            return Ok(());
        }
        return Err("Штатный Unbound не найден — настройка DNS на этой модели недоступна".into());
    }
    if mode == Mode::Custom && entries.iter().any(Entry::is_tls) && !unbound_tls_supported() {
        return Err("Сборка штатного Unbound не поддерживает DoT (TLS)".into());
    }
    let ca_path = ca_bundle();
    let ca = ca_path.as_deref().and_then(|p| p.to_str());
    let head_path = std::path::Path::new(UNBOUND_HEAD);
    let (current_head, from_data) = read_current_head();
    let managed = from_data && has_head_marker(&current_head);
    let stock_path = data_dir.join("dns").join("unbound.conf.head.stock");
    let current_conf = std::fs::read_to_string(conf_path).unwrap_or_default();
    let resolv = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let domain_fallback = parse_domain_list(&search_domains(&resolv).join(" "));

    let mut dhcp = read_dhcp_state(data_dir);
    if dhcp.domains.is_empty() {
        dhcp.domains = domain_fallback;
    }
    if dhcp.servers.is_empty() {
        let stock_for_parse = if managed {
            std::fs::read_to_string(&stock_path)
                .ok()
                .or_else(|| std::fs::read_to_string(UNBOUND_HEAD_DEFAULT).ok())
        } else {
            Some(current_head.clone())
        };
        if let Some(sh) = stock_for_parse.as_deref() {
            let parsed = parse_dhcp_from_stock(&current_conf, sh, &resolv);
            if !parsed.servers.is_empty() {
                dhcp.servers = parsed.servers;
            }
        }
    }

    if mode == Mode::Auto && !managed {
        return Ok(());
    }

    let stock_head = if managed {
        std::fs::read_to_string(&stock_path)
            .ok()
            .or_else(|| std::fs::read_to_string(UNBOUND_HEAD_DEFAULT).ok())
            .ok_or_else(|| "Не найден исходный конфиг Unbound для управления DNS".to_string())?
    } else {
        current_head.clone()
    };
    let next_head = match mode {
        Mode::Auto => format!("{}\n", stock_head.trim_end_matches('\n')),
        Mode::Custom | Mode::Dhcp => {
            if mode == Mode::Dhcp && dhcp.servers.is_empty() {
                return Err("DNS из DHCP не найден — не удалось определить серверы для режима DHCP".into());
            }
            render_managed_head(&stock_head, mode, entries, &dhcp, ca)?
        }
    };
    let next_conf = full_conf(&next_head, &dhcp);
    let pin = mode != Mode::Auto;
    let head_changed = next_head != current_head || !from_data;
    let conf_changed = next_conf != current_conf;
    let flag_changed = (pin && !is_immutable(head_path)) || (!pin && from_data && is_immutable(head_path));
    if !head_changed && !conf_changed && !flag_changed {
        let dhcp_bytes = serde_json::to_vec_pretty(&dhcp).ok();
        let old_bytes = std::fs::read(dhcp_state_path(data_dir)).ok();
        if dhcp_bytes.is_some() && dhcp_bytes != old_bytes && mode != Mode::Auto {
            let _ = save_dhcp_state(data_dir, &dhcp);
        }
        return Ok(());
    }
    validate_unbound(&next_conf, data_dir)?;

    let prev_head = HeadSnapshot {
        existed: from_data,
        text: current_head.clone(),
        immutable: from_data && is_immutable(head_path),
    };
    let prev_stock = std::fs::read_to_string(&stock_path).ok();
    let prev_dhcp = std::fs::read(dhcp_state_path(data_dir)).ok();

    if !managed && pin {
        if let Err(e) = atomic_write(&stock_path, stock_head.as_bytes(), 0o600) {
            return Err(format!("не удалось сохранить исходный unbound.conf.head: {e}"));
        }
    }
    let head_result = (|| -> Result<(), String> {
        if from_data && is_immutable(head_path) && (head_changed || !pin) {
            set_immutable(head_path, false)?;
        }
        if head_changed {
            write_system_file(head_path, next_head.as_bytes(), 0o644)?;
        }
        if pin && !is_immutable(head_path) {
            set_immutable(head_path, true)?;
        } else if !pin && from_data && is_immutable(head_path) {
            set_immutable(head_path, false)?;
        }
        Ok(())
    })();
    if let Err(e) = head_result {
        rollback_linux(data_dir, head_path, &prev_head, prev_stock.as_deref(), prev_dhcp.as_deref());
        return Err(e);
    }
    if pin || mode == Mode::Auto {
        let _ = save_dhcp_state(data_dir, &dhcp);
    }
    if conf_changed {
        if let Err(e) = write_system_file(conf_path, next_conf.as_bytes(), 0o644) {
            rollback_linux(data_dir, head_path, &prev_head, prev_stock.as_deref(), prev_dhcp.as_deref());
            return Err(e);
        }
        if let Err(e) = reload_unbound() {
            let _ = write_system_file(conf_path, current_conf.as_bytes(), 0o644);
            rollback_linux(data_dir, head_path, &prev_head, prev_stock.as_deref(), prev_dhcp.as_deref());
            let _ = reload_unbound();
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn hook_sync(data_dir: &std::path::Path) -> Result<(), String> {
    let _lock = lock_dns_dir(data_dir)?;
    let s = load_settings(data_dir)?;
    let mode = Mode::effective(&s.dns_mode, &s.dns_servers);
    let entries = servers(&s.dns_servers);
    let new = parse_dhcp_env(&|k| std::env::var(k).ok());
    let old = read_dhcp_state(data_dir);
    let prev_dhcp = std::fs::read(dhcp_state_path(data_dir)).ok();
    let state = merge_dhcp_state(old.clone(), new);
    if state != old {
        save_dhcp_state(data_dir, &state)?;
    }
    if mode == Mode::Auto {
        return Ok(());
    }
    let head_path = std::path::Path::new(UNBOUND_HEAD);
    let (current_head, from_data) = read_current_head();
    let managed = from_data && has_head_marker(&current_head);
    let stock_path = data_dir.join("dns").join("unbound.conf.head.stock");
    let stock_head = if managed {
        std::fs::read_to_string(&stock_path)
            .ok()
            .or_else(|| std::fs::read_to_string(UNBOUND_HEAD_DEFAULT).ok())
            .ok_or_else(|| "Не найден исходный конфиг Unbound для управления DNS".to_string())?
    } else {
        current_head.clone()
    };
    let ca_path = ca_bundle();
    let ca = ca_path.as_deref().and_then(|p| p.to_str());
    if mode == Mode::Custom && entries.iter().any(Entry::is_tls) && !unbound_tls_supported() {
        return Err("Сборка штатного Unbound не поддерживает DoT (TLS)".into());
    }
    let rendered = render_managed_head(&stock_head, mode, &entries, &state, ca)?;
    validate_unbound(&full_conf(&rendered, &state), data_dir)?;
    let prev_stock = std::fs::read_to_string(&stock_path).ok();
    let prev_head = HeadSnapshot {
        existed: from_data,
        text: current_head.clone(),
        immutable: from_data && is_immutable(head_path),
    };
    if !managed {
        if let Err(e) = atomic_write(&stock_path, stock_head.as_bytes(), 0o600) {
            return Err(format!("не удалось сохранить исходный unbound.conf.head: {e}"));
        }
    }
    if rendered != current_head || !from_data {
        let res = (|| -> Result<(), String> {
            if from_data && is_immutable(head_path) {
                set_immutable(head_path, false)?;
            }
            write_system_file(head_path, rendered.as_bytes(), 0o644)?;
            set_immutable(head_path, true)?;
            Ok(())
        })();
        if let Err(e) = res {
            rollback_linux(data_dir, head_path, &prev_head, prev_stock.as_deref(), prev_dhcp.as_deref());
            return Err(e);
        }
    } else if !is_immutable(head_path) {
        set_immutable(head_path, true)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(target_os = "linux")]
fn ensure_hook(data_dir: &std::path::Path) {
    let Ok(exe) = std::env::current_exe() else {
        log::warn!("DNS: не удалось определить путь jarvis для хука dhcpcd");
        return;
    };
    let script = format!(
        "#!/bin/sh\n# Jarvis DNS: update managed unbound.conf.head before the stock 21-unbound.conf hook.\n_jarvis_exe={}\n_jarvis_data={}\nif [ -x \"$_jarvis_exe\" ]; then\n\t\"$_jarvis_exe\" dns-sync \"$_jarvis_data\" >/dev/null 2>&1 || true\nfi\n",
        shell_quote(&exe.to_string_lossy()),
        shell_quote(&data_dir.to_string_lossy())
    );
    let mut dirs: Vec<&std::path::Path> = HOOK_DIRS.iter().map(std::path::Path::new).filter(|p| p.is_dir()).collect();
    if let Some(pos) = dirs.iter().position(|d| d.join("21-unbound.conf").is_file()) {
        dirs.swap(0, pos);
    }
    let Some(dir) = dirs.first() else {
        log::warn!("DNS: каталог хуков dhcpcd не найден");
        return;
    };
    let path = dir.join("20-jarvis-dns");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(script.as_str()) {
        if let Err(e) = write_system_file(&path, script.as_bytes(), 0o755) {
            log::warn!("DNS: не удалось установить хук {}: {e}", path.display());
        }
    }
}

// ---------- Android: netd текущей Wi-Fi сети ----------

#[cfg(any(target_os = "android", test))]
#[derive(Debug, Clone, PartialEq)]
struct AndroidNet {
    netid: String,
    domains: String,
    dns: Vec<String>,
}

#[cfg(any(target_os = "android", test))]
fn valid_domain(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg(any(target_os = "android", test))]
fn parse_android_dumpsys(text: &str) -> Option<AndroidNet> {
    for line in text.lines() {
        if !line.contains("NetworkAgentInfo{")
            || !line.contains("type: WIFI")
            || !line.contains("state: CONNECTED/CONNECTED")
            || !line.contains("InterfaceName: wlan0")
        {
            continue;
        }
        let after = |marker: &str| line.split_once(marker).map(|(_, rest)| rest);
        let Some(netid) = after("network{").and_then(|r| r.split_once('}')).map(|(id, _)| id.trim()) else {
            continue;
        };
        if netid.is_empty() {
            continue;
        }
        let dns: Vec<String> = after("DnsAddresses: [")
            .and_then(|r| r.split_once(']'))
            .map(|(list, _)| {
                list.split(',')
                    .map(str::trim)
                    .filter(|s| s.parse::<IpAddr>().is_ok())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let domains = after("Domains: ")
            .and_then(|r| r.split_whitespace().next())
            .filter(|d| valid_domain(d))
            .unwrap_or("lan")
            .to_string();
        return Some(AndroidNet { netid: netid.to_string(), domains, dns });
    }
    None
}

#[cfg(any(target_os = "android", test))]
fn android_args(net: &AndroidNet, list: &[String]) -> Vec<String> {
    let mut args = vec!["resolver".to_string(), "setnetdns".to_string(), net.netid.clone(), net.domains.clone()];
    args.extend(list.iter().cloned());
    args
}

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;

    #[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
    struct AutoDns {
        netid: String,
        #[serde(default)]
        dns: Vec<String>,
    }

    static APPLIED: Mutex<Option<(String, String, String)>> = Mutex::new(None);

    fn android_network() -> Result<Option<AndroidNet>, String> {
        let out = std::process::Command::new("/system/bin/dumpsys")
            .arg("connectivity")
            .output()
            .map_err(|e| format!("dumpsys недоступен: {e}"))?;
        if !out.status.success() {
            return Err("dumpsys connectivity завершился с ошибкой".into());
        }
        Ok(parse_android_dumpsys(&String::from_utf8_lossy(&out.stdout)))
    }

    fn run_ndc(args: &[String]) -> Result<(), String> {
        let out = std::process::Command::new("/system/bin/ndc")
            .args(args)
            .output()
            .map_err(|e| format!("ndc недоступен: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() || !stdout.trim_start().starts_with("200") {
            let msg = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
            return Err(format!("ndc resolver: {msg}"));
        }
        Ok(())
    }

    fn files(data_dir: &Path) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let dir = data_dir.join("dns");
        let _ = fs::create_dir_all(&dir);
        (dir.join("android.active"), dir.join("android.auto"), dir.join("lock"))
    }

    fn restore_auto(data_dir: &Path, net: Option<AndroidNet>) -> Result<(), String> {
        let (active, auto_path, _) = files(data_dir);
        if !active.is_file() {
            return Ok(());
        }
        let Some(net) = net else {
            return Ok(());
        };
        let saved: Option<AutoDns> = fs::read_to_string(&auto_path).ok().and_then(|s| serde_json::from_str(&s).ok());
        let list = match saved.filter(|a| a.netid == net.netid && !a.dns.is_empty()) {
            Some(a) => a.dns,
            None => net.dns.clone(),
        };
        if !list.is_empty() {
            run_ndc(&android_args(&net, &list))?;
        }
        let _ = fs::remove_file(&active);
        let _ = fs::remove_file(&auto_path);
        if let Ok(mut g) = APPLIED.lock() {
            *g = None;
        }
        Ok(())
    }

    pub fn apply(data_dir: &Path, mode: Mode, entries: &[Entry]) -> Result<(), String> {
        let (active, auto_path, lock_path) = files(data_dir);
        let _lock = fs::OpenOptions::new().create(true).read(true).write(true).open(lock_path).ok();
        let want_servers = if mode == Mode::Custom { entries } else { &[] };
        if want_servers.iter().any(Entry::is_tls) {
            return Err("DoT не поддерживается системным DNS Android 6".into());
        }
        if want_servers.is_empty() {
            if !active.is_file() {
                return Ok(());
            }
            let net = match android_network() {
                Ok(n) => n,
                Err(e) => {
                    log::warn!("DNS: {e}");
                    return Ok(());
                }
            };
            return restore_auto(data_dir, net);
        }
        let net = match android_network()? {
            Some(n) => n,
            None => return Ok(()),
        };
        let list: Vec<String> = want_servers.iter().map(|e| e.ip.to_string()).collect();
        let joined = list.join(", ");
        let key = (net.netid.clone(), net.domains.clone(), joined.clone());
        if active.is_file() && APPLIED.lock().ok().and_then(|g| g.clone()).is_some_and(|saved| saved == key) {
            return Ok(());
        }
        let saved: Option<AutoDns> = fs::read_to_string(&auto_path).ok().and_then(|s| serde_json::from_str(&s).ok());
        if saved.is_none_or(|a| a.netid != net.netid) && !net.dns.is_empty() {
            let auto = AutoDns { netid: net.netid.clone(), dns: net.dns.clone() };
            if let Ok(data) = serde_json::to_string(&auto) {
                let _ = fs::write(&auto_path, data);
            }
        }
        run_ndc(&android_args(&net, &list))?;
        fs::write(&active, &joined).map_err(|e| format!("не удалось сохранить отметку DNS: {e}"))?;
        if let Ok(mut g) = APPLIED.lock() {
            *g = Some(key);
        }
        Ok(())
    }

    pub fn watch(store: crate::settings::Store, data_dir: std::path::PathBuf) {
        let _ = std::thread::Builder::new().name("dns".into()).spawn(move || {
            let mut last_err = String::new();
            loop {
                let (mode_text, servers_text) = store.with(|s| (s.dns_mode.clone(), s.dns_servers.clone()));
                let mode = Mode::effective(&mode_text, &servers_text);
                let entries = servers(&servers_text);
                if let Err(e) = apply(&data_dir, mode, &entries) {
                    if e != last_err {
                        log::warn!("DNS: {e}");
                        last_err = e;
                    }
                } else {
                    last_err.clear();
                }
                std::thread::sleep(std::time::Duration::from_secs(10));
            }
        });
    }
}

// ---------- Общий вход ----------

fn load_settings(data_dir: &std::path::Path) -> Result<crate::settings::Settings, String> {
    let path = data_dir.join("settings.json");
    let data = std::fs::read(&path).map_err(|e| format!("не удалось прочитать {}: {e}", path.display()))?;
    serde_json::from_slice(&data).map_err(|e| format!("некорректный settings.json: {e}"))
}

/// Вызывается из хука dhcpcd: читает настройки и обновляет DHCP-состояние/head.
pub fn cli_sync(data_dir: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        return hook_sync(data_dir);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let s = load_settings(data_dir)?;
        let mode = Mode::effective(&s.dns_mode, &s.dns_servers);
        let entries = servers(&s.dns_servers);
        apply(data_dir, mode, &entries)
    }
}

#[cfg(target_os = "linux")]
pub fn apply(data_dir: &std::path::Path, mode: Mode, entries: &[Entry]) -> Result<(), String> {
    sync_unbound(data_dir, mode, entries)
}

#[cfg(target_os = "android")]
pub fn apply(data_dir: &std::path::Path, mode: Mode, entries: &[Entry]) -> Result<(), String> {
    android::apply(data_dir, mode, entries)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn apply(_data_dir: &std::path::Path, mode: Mode, entries: &[Entry]) -> Result<(), String> {
    if mode == Mode::Auto || mode == Mode::Dhcp || entries.is_empty() {
        Ok(())
    } else {
        Err("Настройка DNS пока поддерживается только на Linux-колонках и Android".into())
    }
}

pub fn init(store: crate::settings::Store, data_dir: std::path::PathBuf) {
    #[cfg(target_os = "linux")]
    {
        ensure_hook(&data_dir);
        let (mode_text, servers_text) = store.with(|s| (s.dns_mode.clone(), s.dns_servers.clone()));
        let mode = Mode::effective(&mode_text, &servers_text);
        let entries = servers(&servers_text);
        if let Err(e) = sync_unbound(&data_dir, mode, &entries) {
            log::warn!("DNS: {e}");
        }
    }
    #[cfg(target_os = "android")]
    {
        android::watch(store, data_dir);
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = (store, data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#"server:
    local-zone: "clck.yandex.net." refuse
forward-zone:
    name: "."
    forward-addr: 77.88.8.1
    forward-addr: 77.88.8.8
"#;

    const STOCK: &str = r#"server:
    local-zone: "clck.yandex.net." refuse
forward-zone:
    name: "."
    forward-addr: 77.88.8.1
    forward-addr: 77.88.8.8
    forward-addr: 192.168.1.1
"#;

    fn entries(text: &str) -> Vec<Entry> {
        servers(&normalize_text(text).unwrap())
    }

    #[test]
    fn normalizes_plain_and_tls() {
        assert_eq!(normalize_text(" 1.1.1.1, 8.8.8.8  1.1.1.1 ").unwrap(), "1.1.1.1, 8.8.8.8");
        assert_eq!(normalize_text("").unwrap(), "");
        assert_eq!(normalize_text("2606:4700:4700:0::1111").unwrap(), "2606:4700:4700::1111");
        assert_eq!(
            normalize_text("tls://1.1.1.1#Cloudflare-DNS.com.").unwrap(),
            "tls://1.1.1.1#cloudflare-dns.com"
        );
        assert_eq!(
            normalize_text("tls://1.1.1.1#cloudflare-dns.com, tls://8.8.8.8#dns.google").unwrap(),
            "tls://1.1.1.1#cloudflare-dns.com, tls://8.8.8.8#dns.google"
        );
    }

    #[test]
    fn rejects_bad_lists() {
        for bad in ["1.1.1", "dns.google", "1.1.1.1:53", "1.1.1.1; reboot", "tls://1.1.1.1", "tls://1.1.1.1#"] {
            assert!(normalize_text(bad).is_err(), "{bad}");
        }
        assert!(normalize_text("1.1.1.1 8.8.8.8 9.9.9.9 4.2.2.1").is_err());
        assert!(normalize_text("1.1.1.1 tls://8.8.8.8#dns.google").is_err());
    }

    #[test]
    fn renders_custom_head_with_split_dns_and_dummy_zone() {
        let list = entries("1.1.1.1, 8.8.8.8");
        let dhcp = DhcpState { servers: vec!["192.168.1.1".into()], domains: vec!["lan".into()] };
        let head = render_managed_head(HEAD, Mode::Custom, &list, &dhcp, None).unwrap();
        assert!(head.contains("local-zone: \"clck.yandex.net.\" refuse"));
        assert!(!head.contains("77.88.8.1"));
        assert!(head.contains("name: \".\"\n    forward-addr: 1.1.1.1\n    forward-addr: 8.8.8.8"));
        assert!(head.contains("name: \"lan\"\n    forward-addr: 192.168.1.1"));
        assert!(head.contains(DUMMY_ZONE));
        assert!(head.find(DUMMY_ZONE).unwrap() < head.find(HEAD_MARKER).unwrap());
        let conf = full_conf(&head, &dhcp);
        let dummy = conf.find(DUMMY_ZONE).unwrap();
        let marker = conf.find(HEAD_MARKER).unwrap();
        assert!(dummy < marker);
        assert!(conf[marker..].contains("forward-addr: \"192.168.1.1\""));
        assert!(conf.trim_end().ends_with("forward-addr: \"192.168.1.1\""));
    }

    #[test]
    fn renders_dhcp_head_with_empty_root_zone() {
        let dhcp = DhcpState { servers: vec!["192.168.1.1".into(), "fdab::1".into()], domains: vec![] };
        let head = render_managed_head(HEAD, Mode::Dhcp, &[], &dhcp, None).unwrap();
        assert!(!head.contains("77.88.8.1"));
        assert!(head.contains("forward-zone:\n    name: \".\"\n"));
        assert!(!head.contains("forward-addr: 1.1.1.1"));
        let conf = full_conf(&head, &dhcp);
        assert!(conf.contains("forward-addr: \"192.168.1.1\""));
        assert!(conf.contains("forward-addr: \"fdab::1\""));
        assert!(!conf.contains("77.88.8.1"));
    }

    #[test]
    fn renders_dot_with_ca_bundle() {
        let list = entries("tls://1.1.1.1#cloudflare-dns.com");
        let dhcp = DhcpState::default();
        let head = render_managed_head(HEAD, Mode::Custom, &list, &dhcp, Some("/etc/ssl/certs/ca-certificates.crt")).unwrap();
        assert!(head.contains("forward-tls-upstream: yes"));
        assert!(head.contains("forward-addr: 1.1.1.1@853#cloudflare-dns.com"));
        assert!(head.contains("tls-cert-bundle: \"/etc/ssl/certs/ca-certificates.crt\""));
        assert!(head.find("tls-cert-bundle").unwrap() < head.find("forward-zone:").unwrap());
        assert!(head.find(DUMMY_ZONE).unwrap() < head.find(HEAD_MARKER).unwrap());
        let err = render_managed_head(HEAD, Mode::Custom, &list, &dhcp, None).unwrap_err();
        assert!(err.contains("DoT"));
    }

    #[test]
    fn auto_head_keeps_stock() {
        let dhcp = DhcpState { servers: vec!["192.168.1.1".into()], domains: vec![] };
        let head = render_managed_head(HEAD, Mode::Auto, &[], &dhcp, None).unwrap();
        assert_eq!(head, HEAD);
        assert!(!head.contains(HEAD_MARKER));
        let conf = full_conf(&head, &dhcp);
        assert!(conf.contains("forward-addr: 77.88.8.1"));
        assert!(conf.trim_end().ends_with("forward-addr: \"192.168.1.1\""));
    }

    #[test]
    fn parses_dhcp_env_ipv4_ipv6_and_domains() {
        let v4 = parse_dhcp_env(&|k| match k {
            "reason" => Some("BOUND".into()),
            "new_domain_name_servers" => Some("192.168.1.1 fdab::1 192.168.1.1".into()),
            "new_domain_search" => Some("lan home.lan".into()),
            "new_domain_name" => Some("lan".into()),
            _ => None,
        });
        assert_eq!(v4.servers, ["192.168.1.1", "fdab::1"]);
        assert_eq!(v4.domains, ["lan", "home.lan"]);
        let v6 = parse_dhcp_env(&|k| match k {
            "reason" => Some("RENEW6".into()),
            "new_dhcp6_name_servers" => Some("fdab::1".into()),
            "new_dhcp6_domain_search" => Some("home.lan".into()),
            "new_domain_name_servers" => Some("9.9.9.9".into()),
            _ => None,
        });
        assert_eq!(v6.servers, ["fdab::1"]);
        assert_eq!(v6.domains, ["home.lan"]);
    }

    #[test]
    fn merges_empty_dhcp_env_with_saved_state() {
        let old = DhcpState { servers: vec!["192.168.1.1".into()], domains: vec!["lan".into()] };
        let new = DhcpState { servers: vec![], domains: vec!["home.lan".into()] };
        let merged = merge_dhcp_state(old.clone(), new);
        assert_eq!(merged.servers, ["192.168.1.1"]);
        assert_eq!(merged.domains, ["home.lan"]);
        assert_eq!(merge_dhcp_state(old.clone(), DhcpState::default()), old);
    }

    #[test]
    fn discovers_dhcp_servers_from_stock_conf() {
        let parsed = parse_dhcp_from_stock(STOCK, HEAD, "domain lan\nnameserver 127.0.0.1\n");
        assert_eq!(parsed.servers, ["192.168.1.1"]);
        assert_eq!(parsed.domains, ["lan"]);
    }

    #[test]
    fn parses_android_wifi_dns_and_builds_ndc_arguments() {
        let text = r#"Current Networks:
  NetworkAgentInfo{ ni{[type: WIFI[], state: CONNECTED/CONNECTED, reason: (unspecified), extra: "AfiNo4ka", roaming: false, failover: false, isAvailable: true]}  network{100}  lp{{InterfaceName: wlan0 LinkAddresses: [fe80::1/64,192.168.1.150/24,]  Routes: [0.0.0.0/0 -> 192.168.1.1 wlan0,] DnsAddresses: [fdab:f6f0:9d60::1,192.168.1.1,] Domains: lan MTU: 0 TcpBufferSizes: 524288,1048576}}  nc{[ Transports: WIFI Capabilities: INTERNET&NOT_RESTRICTED ]} }
"#;
        let net = parse_android_dumpsys(text).unwrap();
        assert_eq!(net.netid, "100");
        assert_eq!(net.domains, "lan");
        assert_eq!(net.dns, ["fdab:f6f0:9d60::1", "192.168.1.1"]);
        assert_eq!(
            android_args(&net, &["1.1.1.1".into(), "8.8.8.8".into()]),
            ["resolver", "setnetdns", "100", "lan", "1.1.1.1", "8.8.8.8"]
        );
        assert!(parse_android_dumpsys("Active default network: 100\n").is_none());
    }
}
