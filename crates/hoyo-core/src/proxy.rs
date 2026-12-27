use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair,
    KeyUsagePurpose, SanType,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{ClientConfig, ServerConfig};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, oneshot, watch};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::games::is_proxy_target_host;

static PROXY_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn is_system_proxy_started() -> bool {
    PROXY_ACTIVE.load(Ordering::SeqCst)
}

#[cfg(windows)]
pub fn enable_system_proxy(ip: &str, port: u16) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            KEY_WRITE,
        )
        .map_err(|e| format!("open Internet Settings registry failed: {e}"))?;

    let server = format!("{ip}:{port}");
    let override_list = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";
    key.set_value("ProxyEnable", &1u32)
        .map_err(|e| format!("set ProxyEnable failed: {e}"))?;
    key.set_value("ProxyServer", &server)
        .map_err(|e| format!("set ProxyServer failed: {e}"))?;
    key.set_value("ProxyOverride", &override_list)
        .map_err(|e| format!("set ProxyOverride failed: {e}"))?;
    notify_wininet_proxy_change();
    PROXY_ACTIVE.store(true, Ordering::SeqCst);
    Ok(())
}

#[cfg(windows)]
pub fn disable_system_proxy() -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            KEY_WRITE,
        )
        .map_err(|e| format!("open Internet Settings registry failed: {e}"))?;

    let _ = key.set_value("ProxyEnable", &0u32);
    let _ = key.set_value("ProxyServer", &"");
    let _ = key.set_value("ProxyOverride", &"");
    notify_wininet_proxy_change();
    PROXY_ACTIVE.store(false, Ordering::SeqCst);
    Ok(())
}

#[cfg(windows)]
fn notify_wininet_proxy_change() {
    const INTERNET_OPTION_SETTINGS_CHANGED: u32 = 39;
    const INTERNET_OPTION_REFRESH: u32 = 37;
    #[link(name = "wininet")]
    unsafe extern "system" {
        fn InternetSetOptionW(
            h_internet: *mut core::ffi::c_void,
            dw_option: u32,
            lp_buffer: *const core::ffi::c_void,
            dw_buffer_length: u32,
        ) -> i32;
    }
    unsafe {
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null(),
            0,
        );
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_REFRESH,
            std::ptr::null(),
            0,
        );
    }
}

#[cfg(not(windows))]
pub fn enable_system_proxy(_ip: &str, _port: u16) -> Result<(), String> {
    PROXY_ACTIVE.store(false, Ordering::SeqCst);
    Ok(())
}

#[cfg(not(windows))]
pub fn disable_system_proxy() -> Result<(), String> {
    PROXY_ACTIVE.store(false, Ordering::SeqCst);
    Ok(())
}

/// RAII guard that guarantees system proxy is disabled on drop.
pub struct SystemProxyGuard;

impl Drop for SystemProxyGuard {
    fn drop(&mut self) {
        if is_system_proxy_started() {
            let _ = disable_system_proxy();
        }
    }
}

struct CaAuthority {
    cert: Certificate,
    key_pair: KeyPair,
    cert_pem: String,
    leaf_cache: Mutex<HashMap<String, Arc<ServerConfig>>>,
}

impl CaAuthority {
    fn load_or_create(ca_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(ca_dir).map_err(|e| format!("create ca dir failed: {e}"))?;
        let crt_path = ca_dir.join("hoyo-mitm-ca.crt");
        let key_path = ca_dir.join("hoyo-mitm-ca.key.pem");

        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "HoYoGachaExport Proxy CA");
        dn.push(DnType::OrganizationName, "HoYoGachaExport");
        params.distinguished_name = dn;

        let key_pair = if let Ok(key_pem) = fs::read_to_string(&key_path)
            && let Ok(kp) = KeyPair::from_pem(&key_pem)
        {
            kp
        } else {
            let kp = KeyPair::generate().map_err(|e| format!("generate CA key failed: {e}"))?;
            let _ = fs::write(&key_path, kp.serialize_pem());
            kp
        };

        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| format!("self-sign CA failed: {e}"))?;
        let cert_pem = cert.pem();
        let _ = fs::write(&crt_path, &cert_pem);

        Ok(Self {
            cert,
            key_pair,
            cert_pem,
            leaf_cache: Mutex::new(HashMap::new()),
        })
    }

    async fn server_config_for_host(&self, host: &str) -> Result<Arc<ServerConfig>, String> {
        {
            let guard = self.leaf_cache.lock().await;
            if let Some(cfg) = guard.get(host) {
                return Ok(cfg.clone());
            }
        }
        let mut params = CertificateParams::new(vec![host.to_string()])
            .map_err(|e| format!("leaf params failed: {e}"))?;
        params.subject_alt_names = vec![SanType::DnsName(
            host.try_into().map_err(|e| format!("invalid dns name: {e}"))?,
        )];
        let leaf_kp = KeyPair::generate().map_err(|e| format!("leaf key gen failed: {e}"))?;
        let leaf_cert = params
            .signed_by(&leaf_kp, &self.cert, &self.key_pair)
            .map_err(|e| format!("leaf sign failed: {e}"))?;

        let leaf_der = CertificateDer::from(leaf_cert.der().to_vec());
        let ca_der = CertificateDer::from(self.cert.der().to_vec());
        let key_pem = leaf_kp.serialize_pem();
        let key_der: PrivateKeyDer<'static> =
            rustls_pemfile::private_key(&mut key_pem.as_bytes())
                .map_err(|e| format!("parse leaf key failed: {e}"))?
                .ok_or_else(|| "missing private key".to_string())?;

        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let cfg = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("rustls versions failed: {e}"))?
            .with_no_client_auth()
            .with_single_cert(vec![leaf_der, ca_der], key_der)
            .map_err(|e| format!("build rustls ServerConfig failed: {e}"))?;
        let arc = Arc::new(cfg);
        let mut guard = self.leaf_cache.lock().await;
        guard.insert(host.to_string(), arc.clone());
        Ok(arc)
    }

    #[allow(dead_code)]
    pub fn ca_pem(&self) -> &str {
        &self.cert_pem
    }
}

fn build_upstream_tls_connector() -> TlsConnector {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("valid TLS protocol versions")
        .with_root_certificates(root_store)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(cfg))
}

/// Starts a selective HTTP/HTTPS MITM proxy on `0.0.0.0:<port>` waiting until a HoYoverse
/// URL containing `authkey=` is captured or `cancel_rx` fires.
pub async fn capture_url_via_proxy(
    port: u16,
    ca_dir: PathBuf,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<String, String> {
    let ca = Arc::new(CaAuthority::load_or_create(&ca_dir)?);
    let listener = TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|e| format!("Failed to bind proxy port {port}: {e}"))?;
    let (url_tx, mut url_rx) = oneshot::channel::<String>();
    let shared_tx = Arc::new(Mutex::new(Some(url_tx)));
    let connector = build_upstream_tls_connector();

    loop {
        tokio::select! {
            res = &mut url_rx => {
                return res.map_err(|_| "Proxy capture channel closed".to_string());
            }
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return Err("Proxy capture canceled".to_string());
                }
            }
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let ca_c = ca.clone();
                let tx_c = shared_tx.clone();
                let conn_c = connector.clone();
                tokio::spawn(async move {
                    let _ = handle_proxy_client(stream, ca_c, conn_c, tx_c).await;
                });
            }
        }
    }
}

async fn emit_if_authkey_url(
    url_str: &str,
    host: &str,
    tx: &Arc<Mutex<Option<oneshot::Sender<String>>>>,
) {
    if is_proxy_target_host(host) && url_str.contains("authkey=") {
        let mut guard = tx.lock().await;
        if let Some(sender) = guard.take() {
            let _ = sender.send(url_str.to_string());
        }
    }
}

async fn handle_proxy_client(
    stream: TcpStream,
    ca: Arc<CaAuthority>,
    connector: TlsConnector,
    url_tx: Arc<Mutex<Option<oneshot::Sender<String>>>>,
) -> Result<(), String> {
    let mut reader = BufReader::new(stream);
    let mut req_line = String::new();
    let n = reader
        .read_line(&mut req_line)
        .await
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 3 {
        return Ok(());
    }
    let method = parts[0];
    let target = parts[1];
    let version = parts[2];

    let mut header_lines = Vec::new();
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).await.map_err(|e| e.to_string())?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        header_lines.push(line);
    }

    let mut client = reader.into_inner();

    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port_str) = target
            .rsplit_once(':')
            .unwrap_or((target, "443"));
        let port: u16 = port_str.parse().unwrap_or(443);

        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .map_err(|e| e.to_string())?;

        if !is_proxy_target_host(host) {
            // Raw TCP tunnel for all non-HoYoverse hosts
            let mut upstream = TcpStream::connect((host, port))
                .await
                .map_err(|e| e.to_string())?;
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            return Ok(());
        }

        // Selective HTTPS MITM for HoYoverse hosts
        let server_cfg = ca.server_config_for_host(host).await?;
        let acceptor = TlsAcceptor::from(server_cfg);
        let tls_client = acceptor
            .accept(client)
            .await
            .map_err(|e| format!("MITM accept failed: {e}"))?;

        let upstream_tcp = TcpStream::connect((host, port))
            .await
            .map_err(|e| e.to_string())?;
        let server_name = ServerName::try_from(host.to_string())
            .map_err(|e| format!("invalid server name: {e}"))?;
        let mut tls_upstream = connector
            .connect(server_name, upstream_tcp)
            .await
            .map_err(|e| format!("upstream TLS failed: {e}"))?;

        let mut tls_reader = BufReader::new(tls_client);
        let mut inner_line = String::new();
        let bytes_read = tls_reader
            .read_line(&mut inner_line)
            .await
            .map_err(|e| e.to_string())?;
        if bytes_read > 0 {
            let iparts: Vec<&str> = inner_line.split_whitespace().collect();
            if iparts.len() >= 2 {
                let path = iparts[1];
                let full_url = if path.starts_with("http://") || path.starts_with("https://") {
                    path.to_string()
                } else {
                    format!("https://{host}{path}")
                };
                emit_if_authkey_url(&full_url, host, &url_tx).await;
            }
            tls_upstream
                .write_all(inner_line.as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            let mut rest_client = tls_reader.into_inner();
            let _ = tokio::io::copy_bidirectional(&mut rest_client, &mut tls_upstream).await;
        }
        return Ok(());
    }

    // Plain HTTP proxy request
    if let Ok(parsed) = url::Url::parse(target) {
        let host = parsed.host_str().unwrap_or("").to_string();
        let port = parsed.port_or_known_default().unwrap_or(80);
        emit_if_authkey_url(target, &host, &url_tx).await;
        let path_q = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => parsed.path().to_string(),
        };
        if let Ok(mut upstream) = TcpStream::connect((host.as_str(), port)).await {
            let forward_line = format!("{method} {path_q} {version}\r\n");
            let _ = upstream.write_all(forward_line.as_bytes()).await;
            for h in &header_lines {
                if !h.to_lowercase().starts_with("proxy-connection:") {
                    let _ = upstream.write_all(h.as_bytes()).await;
                }
            }
            let _ = upstream.write_all(b"\r\n").await;
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        }
    } else {
        let _ = client.read(&mut [0u8; 1]).await;
    }

    Ok(())
}
