//! Minimal blocking client for the GlazeWM IPC (`ws://127.0.0.1:6123`).
//! GlazeWM cloaks windows on workspaces that are not displayed; this tells them
//! apart from other cloaked windows and switches to them.
//! Replies contain window titles, so their contents are never logged.

use serde::Deserialize;
use serde_json::Value;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(100);
const QUERY_TIMEOUT: Duration = Duration::from_millis(300);
/// Switching workspaces takes longer than a query.
const FOCUS_TIMEOUT: Duration = Duration::from_secs(1);

/// A window managed by GlazeWM.
#[derive(Deserialize)]
pub struct ManagedWindow {
    /// Container id used by GlazeWM commands.
    pub id: String,
    /// HWND value.
    pub handle: isize,
}

#[derive(Deserialize)]
struct Reply {
    success: bool,
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    windows: Vec<ManagedWindow>,
    #[serde(default)]
    workspaces: Vec<Value>,
}

/// All windows GlazeWM manages; empty when GlazeWM cannot be reached.
pub fn managed_windows() -> Vec<ManagedWindow> {
    let reply =
        Session::connect(QUERY_TIMEOUT).and_then(|mut session| session.request("query windows"));
    match reply {
        Some(reply) => reply.data.map(|data| data.windows).unwrap_or_default(),
        None => {
            tracing::debug!("GlazeWM window query failed");
            Vec::new()
        }
    }
}

/// Focus a container, restoring it first if it is minimized.
/// Returns `false` if GlazeWM did not accept the commands.
pub fn focus(id: &str, minimized: bool) -> bool {
    let run = || {
        let mut session = Session::connect(FOCUS_TIMEOUT)?;
        // Focusing a container on a hidden workspace does not redraw it, so
        // display that workspace first.
        let workspaces = session.request("query workspaces")?.data?.workspaces;
        let (name, displayed) = find_workspace(&workspaces, id)?;
        if !displayed {
            session.request(&format!("command focus --workspace {name}"))?;
        }
        if minimized {
            session.request(&format!("command --id {id} toggle-minimized"))?;
        }
        session.request(&format!("command focus --container-id {id}"))
    };
    run().is_some()
}

/// Name and `isDisplayed` of the workspace that contains container `id`.
fn find_workspace<'a>(workspaces: &'a [Value], id: &str) -> Option<(&'a str, bool)> {
    fn contains(container: &Value, id: &str) -> bool {
        container["id"].as_str() == Some(id)
            || container["children"]
                .as_array()
                .is_some_and(|children| children.iter().any(|child| contains(child, id)))
    }
    let workspace = workspaces.iter().find(|w| contains(w, id))?;
    Some((
        workspace["name"].as_str()?,
        workspace["isDisplayed"].as_bool()?,
    ))
}

/// One connection; all of its requests share a single deadline.
struct Session {
    socket: WebSocket<TcpStream>,
    deadline: Instant,
}

impl Session {
    fn connect(timeout: Duration) -> Option<Self> {
        let deadline = Instant::now() + timeout;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 6123));
        let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).ok()?;
        set_timeouts(&stream, deadline)?;
        let (socket, _) = tungstenite::client("ws://127.0.0.1:6123", stream).ok()?;
        Some(Self { socket, deadline })
    }

    /// Send `text` and wait for its reply; `None` on error, timeout or failure.
    fn request(&mut self, text: &str) -> Option<Reply> {
        set_timeouts(self.socket.get_ref(), self.deadline)?;
        self.socket.send(Message::text(text)).ok()?;
        loop {
            set_timeouts(self.socket.get_ref(), self.deadline)?;
            if let Message::Text(reply) = self.socket.read().ok()? {
                return parse_reply(&reply);
            }
        }
    }
}

/// Limit socket I/O to the time left; `None` once the deadline has passed.
fn set_timeouts(stream: &TcpStream, deadline: Instant) -> Option<()> {
    let left = deadline.checked_duration_since(Instant::now())?;
    // A zero duration is rejected by the socket API, so an expired deadline fails here.
    stream.set_read_timeout(Some(left)).ok()?;
    stream.set_write_timeout(Some(left)).ok()
}

fn parse_reply(text: &str) -> Option<Reply> {
    serde_json::from_str::<Reply>(text)
        .ok()
        .filter(|reply| reply.success)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_query_windows_reply() {
        let reply = parse_reply(
            r#"{"messageType":"client_response","clientMessage":"query windows","data":{"windows":[{"id":"abc","handle":123,"state":{"type":"minimized"},"displayState":"hidden"}]},"error":null,"success":true}"#,
        )
        .expect("reply should parse");
        let windows = reply.data.expect("data").windows;
        assert_eq!(windows.len(), 1);
        assert_eq!((windows[0].id.as_str(), windows[0].handle), ("abc", 123));
    }

    #[test]
    fn test_find_workspace_through_nested_split() {
        let reply = parse_reply(
            r#"{"success":true,"data":{"workspaces":[{"name":"1","isDisplayed":true,"children":[]},{"name":"2","isDisplayed":false,"children":[{"type":"split","children":[{"type":"split","children":[{"id":"abc"}]}]}]}]}}"#,
        )
        .expect("reply should parse");
        let workspaces = reply.data.expect("data").workspaces;
        assert_eq!(find_workspace(&workspaces, "abc"), Some(("2", false)));
        assert_eq!(find_workspace(&workspaces, "missing"), None);
    }

    #[test]
    fn test_parse_failed_reply() {
        assert!(parse_reply(r#"{"success":false,"data":null,"error":"x"}"#).is_none());
    }
}
