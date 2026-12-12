//! The connection to a server, the same for the three protocols: FTP, FTPS (explicit TLS, rustls
//! on ring, certificates checked against the system's trusted roots) and SFTP (russh, pure Rust;
//! the server's key is pinned in the profile at the first connection the user confirms).

use std::io::Read;
use std::net::ToSocketAddrs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Auth, Profile, Protocol};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const IO_TIMEOUT: Duration = Duration::from_secs(60);
const CHUNK: usize = 256 * 1024;

/// Why a connection or a transfer failed. Only `Other` is worth retrying by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// User name, password or key refused.
    Auth(String),
    /// The server's TLS certificate is not trusted.
    Certificate(String),
    /// SFTP server never confirmed: its key fingerprint, to show the user.
    HostKeyUnknown(String),
    /// SFTP server whose key is not the one confirmed before.
    HostKeyChanged { expected: String, got: String },
    /// The user stopped the transfer.
    Cancelled,
    /// Something to fix in Lucida (profile, preset, photo gone): retrying won't help.
    Setup(String),
    /// Network, server or file error.
    Other(String),
}

impl Error {
    pub fn retriable(&self) -> bool {
        matches!(self, Error::Other(_))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Auth(e) => write!(f, "{}: {e}", tx!("accesso rifiutato", "login refused")),
            Error::Certificate(e) => write!(f, "{}: {e}", tx!("certificato del server non attendibile", "server certificate not trusted")),
            Error::HostKeyUnknown(fp) => write!(f, "{} ({fp})", tx!("server SFTP non ancora confermato: confermalo in Server di invio", "SFTP server not confirmed yet: confirm it in Upload servers")),
            Error::HostKeyChanged { expected, got } => write!(
                f,
                "{} ({expected} → {got})",
                tx!("la chiave del server SFTP è cambiata: possibile server falso, invio bloccato", "the SFTP server key changed: possibly a fake server, sending blocked")
            ),
            Error::Cancelled => write!(f, "{}", tx!("annullato", "cancelled")),
            Error::Setup(e) => write!(f, "{e}"),
            Error::Other(e) => write!(f, "{e}"),
        }
    }
}

/// One open connection. Paths are remote paths with `/`; relative ones start at the login folder.
pub trait Transport: Send {
    /// Creates `dir` and its missing parents.
    fn mkdir_all(&mut self, dir: &str) -> Result<(), Error>;
    fn exists(&mut self, path: &str) -> Result<bool, Error>;
    /// Uploads `local` to `remote`; `progress` gets the bytes sent so far and returns false to stop.
    fn put(&mut self, local: &Path, remote: &str, progress: &mut dyn FnMut(u64) -> bool) -> Result<(), Error>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error>;
    fn remove(&mut self, path: &str) -> Result<(), Error>;
}

pub fn connect(p: &Profile, secret: &str) -> Result<Box<dyn Transport>, Error> {
    match p.protocol {
        Protocol::Ftp | Protocol::Ftps => Ftp::connect(p, secret).map(|f| Box::new(f) as Box<dyn Transport>),
        Protocol::Sftp => Sftp::connect(p, secret).map(|s| Box::new(s) as Box<dyn Transport>),
    }
}

/// `a/b/c` → `["a", "a/b", "a/b/c"]` (keeping a leading `/`).
fn prefixes(dir: &str) -> Vec<String> {
    let abs = dir.starts_with('/');
    let parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    (1..=parts.len()).map(|n| format!("{}{}", if abs { "/" } else { "" }, parts[..n].join("/"))).collect()
}

// ---------------------------------------------------------------- FTP / FTPS

struct Ftp {
    s: suppaftp::RustlsFtpStream,
}

fn ftp_err(e: suppaftp::FtpError) -> Error {
    use suppaftp::FtpError;
    let text = e.to_string();
    match &e {
        FtpError::UnexpectedResponse(r) if r.status.code() == 530 => Error::Auth(text),
        // rustls reports it as a connection or TLS error, depending on when it notices.
        _ if text.to_lowercase().contains("certificate") => Error::Certificate(text),
        _ => Error::Other(text),
    }
}

/// TLS settings: ring, TLS 1.2 and 1.3, roots from the operating system (so a company or `mkcert`
/// authority the system trusts is trusted here too).
// ring rather than rustls' default aws-lc-rs: no C library built behind the user's back (see
// deny.toml). rustls marks it deprecated only for lacking post-quantum key exchange.
#[allow(deprecated)]
fn tls_config() -> Result<Arc<rustls::ClientConfig>, Error> {
    let mut roots = rustls::RootCertStore::empty();
    for c in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(c);
    }
    if roots.is_empty() {
        return Err(Error::Certificate(tx!("nessun certificato di sistema trovato", "no system certificates found").into()));
    }
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::Other(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

impl Ftp {
    fn connect(p: &Profile, password: &str) -> Result<Self, Error> {
        let addr = (p.host.as_str(), p.port)
            .to_socket_addrs()
            .map_err(|e| Error::Other(tf!("indirizzo non trovato ({}): {e}", "address not found ({}): {e}", p.host)))?
            .next()
            .ok_or_else(|| Error::Other(tf!("indirizzo non trovato: {}", "address not found: {}", p.host)))?;
        let tcp = std::net::TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| Error::Other(e.to_string()))?;
        let _ = tcp.set_read_timeout(Some(IO_TIMEOUT));
        let _ = tcp.set_write_timeout(Some(IO_TIMEOUT));
        let mut s = suppaftp::RustlsFtpStream::connect_with_stream(tcp).map_err(ftp_err)?;
        if p.protocol == Protocol::Ftps {
            s = s.into_secure(suppaftp::RustlsConnector::from(tls_config()?), &p.host).map_err(ftp_err)?;
        }
        // Servers behind NAT often announce a private address for passive mode: use the control one.
        s.set_passive_nat_workaround(true);
        s.login(p.user.as_str(), password).map_err(ftp_err)?;
        s.transfer_type(suppaftp::types::FileType::Binary).map_err(ftp_err)?;
        Ok(Self { s })
    }
}

impl Transport for Ftp {
    fn mkdir_all(&mut self, dir: &str) -> Result<(), Error> {
        for d in prefixes(dir) {
            // "Already exists" is an error too: only the upload tells whether the folder is usable.
            let _ = self.s.mkdir(&d);
        }
        Ok(())
    }

    fn exists(&mut self, path: &str) -> Result<bool, Error> {
        // SIZE answers 550 when the file isn't there; some servers lack SIZE: then look at NLST.
        match self.s.size(path) {
            Ok(_) => Ok(true),
            Err(suppaftp::FtpError::UnexpectedResponse(r)) if r.status.code() == 550 => Ok(false),
            Err(_) => {
                let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
                let list = self.s.nlst(if dir.is_empty() { None } else { Some(dir) }).unwrap_or_default();
                Ok(list.iter().any(|l| l.rsplit('/').next() == Some(name)))
            }
        }
    }

    fn put(&mut self, local: &Path, remote: &str, progress: &mut dyn FnMut(u64) -> bool) -> Result<(), Error> {
        use std::io::Write;
        let mut f = std::fs::File::open(local).map_err(|e| Error::Other(tf!("{}: {e}", "{}: {e}", local.display())))?;
        let mut up = self.s.put_with_stream(remote).map_err(ftp_err)?;
        let mut buf = vec![0u8; CHUNK];
        let mut sent = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(|e| Error::Other(e.to_string()))?;
            if n == 0 {
                break;
            }
            up.write_all(&buf[..n]).map_err(|e| Error::Other(e.to_string()))?;
            sent += n as u64;
            if !progress(sent) {
                let _ = self.s.abort(up);
                let _ = self.s.rm(remote);
                return Err(Error::Cancelled);
            }
        }
        up.finish().map_err(ftp_err)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.s.rename(from, to).map_err(ftp_err)
    }

    fn remove(&mut self, path: &str) -> Result<(), Error> {
        self.s.rm(path).map_err(ftp_err)
    }
}

impl Drop for Ftp {
    fn drop(&mut self) {
        let _ = self.s.quit();
    }
}

// ---------------------------------------------------------------- SFTP

struct Sftp {
    rt: tokio::runtime::Runtime,
    sftp: russh_sftp::client::SftpSession,
    session: russh::client::Handle<HostCheck>,
}

/// Accepts the server only when its key is the one confirmed before; records what it saw.
struct HostCheck {
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

pub fn fingerprint(k: &russh::keys::PublicKey) -> String {
    k.fingerprint(russh::keys::HashAlg::Sha256).to_string()
}

impl russh::client::Handler for HostCheck {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &russh::keys::PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fp = match key {
            russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => fingerprint(key),
            russh::keys::PublicKeyOrCertificate::Certificate(c) => c.public_key().fingerprint(russh::keys::HashAlg::Sha256).to_string(),
        };
        let ok = self.expected.as_deref() == Some(fp.as_str());
        if let Ok(mut s) = self.seen.lock() {
            *s = Some(fp);
        }
        Ok(ok)
    }
}

fn sftp_err(e: russh_sftp::client::error::Error) -> Error {
    Error::Other(e.to_string())
}

impl Sftp {
    fn connect(p: &Profile, secret: &str) -> Result<Self, Error> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| Error::Other(e.to_string()))?;
        let seen = Arc::new(Mutex::new(None));
        let check = HostCheck { expected: p.host_key.clone(), seen: seen.clone() };
        let config = Arc::new(russh::client::Config {
            inactivity_timeout: Some(IO_TIMEOUT * 5),
            keepalive_interval: Some(Duration::from_secs(20)),
            ..Default::default()
        });
        let addr = (p.host.clone(), p.port);
        let (session, sftp) = rt.block_on(async {
            let connected = tokio::time::timeout(CONNECT_TIMEOUT, russh::client::connect(config, addr, check)).await.map_err(|_| Error::Other(tx!("il server non risponde", "the server does not answer").into()))?;
            let mut session = match connected {
                Ok(s) => s,
                Err(e) => {
                    let got = seen.lock().ok().and_then(|s| s.clone());
                    return Err(match (got, &p.host_key) {
                        (Some(got), None) => Error::HostKeyUnknown(got),
                        (Some(got), Some(expected)) if &got != expected => Error::HostKeyChanged { expected: expected.clone(), got },
                        _ => Error::Other(e.to_string()),
                    });
                }
            };
            let auth = match &p.auth {
                Auth::Password => session.authenticate_password(p.user.clone(), secret.to_string()).await,
                Auth::Key(path) => {
                    let pass = (!secret.is_empty()).then_some(secret);
                    let key = russh::keys::load_secret_key(path, pass).map_err(|e| Error::Auth(tf!("chiave {}: {e}", "key {}: {e}", path.display())))?;
                    let hash = session.best_supported_rsa_hash().await.map_err(|e| Error::Other(e.to_string()))?.flatten();
                    session.authenticate_publickey(p.user.clone(), russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await
                }
            }
            .map_err(|e| Error::Other(e.to_string()))?;
            if !auth.success() {
                return Err(Error::Auth(tx!("utente, password o chiave non accettati", "user, password or key not accepted").into()));
            }
            let channel = session.channel_open_session().await.map_err(|e| Error::Other(e.to_string()))?;
            channel.request_subsystem(true, "sftp").await.map_err(|e| Error::Other(e.to_string()))?;
            let sftp = russh_sftp::client::SftpSession::new(channel.into_stream()).await.map_err(sftp_err)?;
            sftp.set_timeout(IO_TIMEOUT.as_secs());
            Ok((session, sftp))
        })?;
        Ok(Self { rt, sftp, session })
    }
}

impl Transport for Sftp {
    fn mkdir_all(&mut self, dir: &str) -> Result<(), Error> {
        let sftp = &self.sftp;
        self.rt.block_on(async {
            for d in prefixes(dir) {
                if !sftp.try_exists(d.clone()).await.map_err(sftp_err)? {
                    sftp.create_dir(d).await.map_err(sftp_err)?;
                }
            }
            Ok(())
        })
    }

    fn exists(&mut self, path: &str) -> Result<bool, Error> {
        self.rt.block_on(self.sftp.try_exists(path.to_string())).map_err(sftp_err)
    }

    fn put(&mut self, local: &Path, remote: &str, progress: &mut dyn FnMut(u64) -> bool) -> Result<(), Error> {
        use russh_sftp::protocol::OpenFlags;
        use tokio::io::AsyncWriteExt;
        let mut f = std::fs::File::open(local).map_err(|e| Error::Other(tf!("{}: {e}", "{}: {e}", local.display())))?;
        let sftp = &self.sftp;
        self.rt.block_on(async {
            let mut out = sftp.open_with_flags(remote.to_string(), OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE).await.map_err(sftp_err)?;
            let mut buf = vec![0u8; CHUNK];
            let mut sent = 0u64;
            loop {
                let n = f.read(&mut buf).map_err(|e| Error::Other(e.to_string()))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).await.map_err(|e| Error::Other(e.to_string()))?;
                sent += n as u64;
                if !progress(sent) {
                    let _ = out.shutdown().await;
                    let _ = sftp.remove_file(remote.to_string()).await;
                    return Err(Error::Cancelled);
                }
            }
            out.shutdown().await.map_err(|e| Error::Other(e.to_string()))
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.rt.block_on(self.sftp.rename(from.to_string(), to.to_string())).map_err(sftp_err)
    }

    fn remove(&mut self, path: &str) -> Result<(), Error> {
        self.rt.block_on(self.sftp.remove_file(path.to_string())).map_err(sftp_err)
    }
}

impl Drop for Sftp {
    fn drop(&mut self) {
        let _ = self.rt.block_on(async {
            let _ = self.sftp.close().await;
            self.session.disconnect(russh::Disconnect::ByApplication, "", "en").await
        });
    }
}

/// Connects, writes and deletes a small file in the profile's folder (its part before the first
/// variable). Returns the folder tried.
pub fn test(p: &Profile, secret: &str) -> Result<String, Error> {
    let mut t = connect(p, secret)?;
    let base = p.remote_dir.split('{').next().unwrap_or("").trim_end_matches('/').to_string();
    let base = if base.is_empty() && p.remote_dir.starts_with('/') { "/".to_string() } else { base };
    if !base.is_empty() && base != "/" {
        t.mkdir_all(&base)?;
    }
    let tmp = std::env::temp_dir().join(format!("lucida-test-{}.txt", std::process::id()));
    std::fs::write(&tmp, b"Lucida upload test\n").map_err(|e| Error::Other(e.to_string()))?;
    let name = format!(".lucida-test-{}.txt", std::process::id());
    let remote = super::join(&base, &name);
    let r = t.put(&tmp, &remote, &mut |_| true).and_then(|_| t.remove(&remote));
    let _ = std::fs::remove_file(&tmp);
    r.map(|_| if base.is_empty() { tx!("cartella iniziale", "login folder").to_string() } else { base })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_prefixes() {
        assert_eq!(prefixes("a/b/c"), vec!["a", "a/b", "a/b/c"]);
        assert_eq!(prefixes("/in//2026/"), vec!["/in", "/in/2026"]);
        assert_eq!(prefixes("./x"), vec!["x"]);
        assert!(prefixes("").is_empty());
    }
}
