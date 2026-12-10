//! A tiny HTTP/1.1 server for tests: serves recorded responses by method +
//! path and remembers every request, so Vault, NetBox/Nautobot, webhooks and
//! device APIs are tested without the real services.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// Path including the query string.
    pub path: String,
    /// Header names lower-cased.
    pub headers: HashMap<String, String>,
    pub body: String,
}

#[derive(Clone)]
pub struct Route {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
}

pub struct TestServer {
    pub url: String,
    pub requests: Arc<Mutex<Vec<Request>>>,
}

impl TestServer {
    /// Routes are keyed by `"GET /path?query"`; a key without a query also
    /// matches requests with one. Unknown routes answer 404.
    pub fn start(routes: Vec<(&str, Route)>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        // `{{BASE}}` in a body becomes this server's URL (for absolute links).
        let routes: HashMap<String, Route> = routes
            .into_iter()
            .map(|(k, mut v)| {
                v.body = v.body.replace("{{BASE}}", &url);
                (k.to_string(), v)
            })
            .collect();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some(req) = read_request(&mut stream) else {
                    continue;
                };
                let exact = format!("{} {}", req.method, req.path);
                let no_query = format!(
                    "{} {}",
                    req.method,
                    req.path.split('?').next().unwrap_or("")
                );
                let route = routes
                    .get(&exact)
                    .or_else(|| routes.get(&no_query))
                    .cloned();
                if let Ok(mut s) = seen.lock() {
                    s.push(req);
                }
                let route = route.unwrap_or(Route {
                    status: 404,
                    content_type: "text/plain",
                    body: "not found".into(),
                });
                let head = format!(
                    "HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    route.status,
                    route.content_type,
                    route.body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(route.body.as_bytes());
            }
        });
        TestServer { url, requests }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().map(|r| r.clone()).unwrap_or_default()
    }
}

pub fn json(body: &str) -> Route {
    Route {
        status: 200,
        content_type: "application/json",
        body: body.to_string(),
    }
}

pub fn status(code: u16, body: &str) -> Route {
    Route {
        status: code,
        content_type: "application/json",
        body: body.to_string(),
    }
}

pub fn text(content_type: &'static str, body: &str) -> Route {
    Route {
        status: 200,
        content_type,
        body: body.to_string(),
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).ok()?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).ok()?;
    Some(Request {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_requests_and_serves_routes() {
        let server = TestServer::start(vec![("POST /hook", text("text/plain", "ok"))]);
        let agent = ureq::AgentBuilder::new().build();
        let reply = agent
            .post(&format!("{}/hook?x=1", server.url))
            .send_string("{\"a\":1}")
            .expect("post")
            .into_string()
            .expect("body");
        assert_eq!(reply, "ok");
        assert!(agent.get(&format!("{}/nope", server.url)).call().is_err());
        let seen = server.requests();
        assert_eq!(seen[0].method, "POST");
        assert_eq!(seen[0].body, "{\"a\":1}");
    }
}
