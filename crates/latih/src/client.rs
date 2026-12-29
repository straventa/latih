//! The one way Latih sends anything: no redirects, no TLS, 10 seconds at most,
//! a bounded answer, and only to an address that was checked.

use axum::body::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::Uri;
use hyper_util::rt::TokioIo;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use tokio::net::{lookup_host, TcpStream};

pub const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ANSWER: usize = 64 * 1024;

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub enum SendError {
    Timeout,
    /// In plain words, without headers or body.
    Failed(String),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::Timeout => f.write_str("no answer in time"),
            SendError::Failed(why) => f.write_str(why),
        }
    }
}

fn failed(why: impl Into<String>) -> SendError {
    SendError::Failed(why.into())
}

/// Link-local, cloud metadata and addresses that name no single host.
fn never(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.octets()[0] == 0
                // Metadata services of Alibaba Cloud and Oracle Cloud.
                || v4 == Ipv4Addr::new(100, 100, 100, 200)
                || v4 == Ipv4Addr::new(192, 0, 0, 192)
        }
        IpAddr::V6(v6) => {
            v6.is_unspecified()
                || v6.is_multicast()
                || v6.segments()[0] & 0xffc0 == 0xfe80
                // The metadata service of AWS over IPv6.
                || v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254)
        }
    }
}

/// Whether `host` is written as an address that is never called.
pub fn never_name(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.parse::<IpAddr>()
        .is_ok_and(|ip| never(ip.to_canonical()))
}

#[derive(Clone, Default)]
pub struct Client {
    /// Hosts that may be other than loopback, from `--allow-target`.
    allowed: Vec<String>,
}

impl Client {
    pub fn new(allowed: Vec<String>) -> Client {
        Client { allowed }
    }

    pub async fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: Vec<u8>,
        timeout: Duration,
    ) -> Result<Answer, SendError> {
        let call = self.call(method, url, headers, body);
        tokio::time::timeout(timeout.min(TIMEOUT), call)
            .await
            .unwrap_or(Err(SendError::Timeout))
    }

    /// The addresses of `host`, all of them allowed.
    async fn addresses(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, SendError> {
        let name = host.trim_start_matches('[').trim_end_matches(']');
        let found: Vec<SocketAddr> = lookup_host((name, port))
            .await
            .map_err(|_| failed(format!("the host {host} has no address")))?
            .collect();
        let listed = self.allowed.iter().any(|a| a.eq_ignore_ascii_case(host));
        for address in &found {
            let ip = address.ip().to_canonical();
            if never(ip) {
                return Err(failed(format!("{host} is an address Latih never calls")));
            }
            if !ip.is_loopback() && !listed {
                return Err(failed(format!(
                    "{host} is not on this computer; name it with --allow-target {host}"
                )));
            }
        }
        Ok(found)
    }

    async fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: Vec<u8>,
    ) -> Result<Answer, SendError> {
        let uri: Uri = url
            .parse()
            .map_err(|_| failed("the address is not a URL"))?;
        if uri.scheme_str() != Some("http") {
            return Err(failed("only http addresses can be called"));
        }
        let authority = uri.authority().map(|a| a.as_str()).unwrap_or_default();
        let host = uri.host().unwrap_or_default();
        if host.is_empty() || authority.contains('@') {
            return Err(failed("the address has no plain host name"));
        }
        let addresses = self.addresses(host, uri.port_u16().unwrap_or(80)).await?;
        // Connect to an address that was checked, not to the name again.
        let mut stream = None;
        for address in addresses {
            stream = TcpStream::connect(address).await.ok();
            if stream.is_some() {
                break;
            }
        }
        let stream = stream.ok_or_else(|| failed(format!("cannot connect to {authority}")))?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|_| failed("the connection failed"))?;
        tokio::spawn(connection);
        let path = uri.path_and_query().map_or("/", |p| p.as_str());
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(path)
            .header("Host", authority)
            .header("Connection", "close");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let request = request
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| failed("a header cannot be sent"))?;
        let response = sender
            .send_request(request)
            .await
            .map_err(|_| failed("the connection closed with no answer"))?;
        let status = response.status().as_u16();
        let body = Limited::new(response.into_body(), MAX_ANSWER)
            .collect()
            .await
            .map_err(|_| failed("the answer is too long or was cut off"))?
            .to_bytes()
            .to_vec();
        Ok(Answer { status, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_link_local_are_never_called() {
        for ip in [
            "169.254.169.254",
            "::ffff:169.254.169.254",
            "fe80::1",
            "fd00:ec2::254",
            "100.100.100.200",
            "0.0.0.0",
            "::",
            "255.255.255.255",
            "224.0.0.1",
            "ff02::1",
            "192.0.0.192",
        ] {
            let ip: IpAddr = ip.parse().unwrap();
            assert!(never(ip.to_canonical()), "{ip}");
        }
        for ip in ["127.0.0.1", "::1", "10.0.0.5", "203.0.113.7"] {
            assert!(!never(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn an_address_off_this_computer_needs_permission() {
        let client = Client::default();
        let refused = client.addresses("203.0.113.7", 80).await;
        assert!(matches!(refused, Err(SendError::Failed(why)) if why.contains("--allow-target")));
        let listed = Client::new(vec!["203.0.113.7".into(), "169.254.169.254".into()]);
        assert!(listed.addresses("203.0.113.7", 80).await.is_ok());
        assert!(listed.addresses("169.254.169.254", 80).await.is_err());
    }

    /// Answers one call with `length` bytes.
    fn answering(length: usize) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 1024]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&vec![b'a'; length]);
        });
        port
    }

    #[tokio::test]
    async fn an_answer_is_read_up_to_64_kib() {
        for (length, read) in [(64 * 1024, true), (64 * 1024 + 1, false)] {
            let url = format!("http://127.0.0.1:{}/", answering(length));
            let sent = Client::default()
                .send("POST", &url, &[], Vec::new(), TIMEOUT)
                .await;
            assert_eq!(sent.is_ok(), read, "{length}");
        }
    }

    #[tokio::test]
    async fn an_address_with_a_user_name_is_not_called() {
        let url = format!("http://user@127.0.0.1:{}/", answering(0));
        let sent = Client::default()
            .send("POST", &url, &[], Vec::new(), TIMEOUT)
            .await;
        assert!(matches!(sent, Err(SendError::Failed(why)) if why.contains("plain host name")));
    }
}
