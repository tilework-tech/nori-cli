//! Whether to offer the Nori TV commands.
//!
//! Organizations get Nori TV through one flag, which their Nori Sessions
//! server reports. The commands are offered when any organization the
//! signed-in person belongs to has it on. The last known answer is kept in
//! `$NORI_HOME`, so the commands do not come and go while a new answer loads
//! or when a server cannot be reached.

use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;
use tracing::debug;

use crate::analytics::authenticated_token;
use crate::analytics::is_human_username;
use crate::analytics::read_auth;

const CACHE_FILENAME: &str = "nori-tv.json";
/// The whole check, sign-in renewal included. It runs on its own thread.
const CHECK_DEADLINE: Duration = Duration::from_secs(15);

static OFFERED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Serialize, Deserialize)]
struct CachedAnswer {
    offered: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Features {
    /// Absent on servers that predate the field.
    integration_nori_tv: Option<bool>,
}

/// Whether to offer the Nori TV commands. False until
/// [`load_nori_tv_offer`] finds an answer.
pub fn nori_tv_offered() -> bool {
    OFFERED.load(Ordering::Relaxed)
}

/// Apply the last known answer at once, then check for a new one in the
/// background. Never blocks on the network.
pub fn load_nori_tv_offer(nori_home: &Path) {
    OFFERED.store(read_cached_answer(nori_home), Ordering::Relaxed);
    let nori_home = nori_home.to_path_buf();
    let config_root = dirs::home_dir();
    let spawned = std::thread::Builder::new()
        .name("nori-tv-offer".to_string())
        .spawn(move || refresh(nori_home, config_root));
    if let Err(error) = spawned {
        debug!("could not start the Nori TV check: {error}");
    }
}

fn refresh(nori_home: PathBuf, config_root: Option<PathBuf>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let answer = runtime.block_on(async {
        tokio::time::timeout(CHECK_DEADLINE, check(config_root.as_deref()))
            .await
            .ok()
            .flatten()
    });
    let Some(offered) = answer else {
        debug!("no new answer on whether to offer Nori TV; keeping the last one");
        return;
    };
    OFFERED.store(offered, Ordering::Relaxed);
    if let Err(error) = write_cached_answer(&nori_home, offered) {
        debug!("could not save whether to offer Nori TV: {error}");
    }
}

/// `None` when there is no reliable answer.
async fn check(config_root: Option<&Path>) -> Option<bool> {
    let Some(auth) = read_auth(config_root).await else {
        return Some(false);
    };
    if !auth.username.as_deref().is_some_and(is_human_username) {
        return Some(false);
    }
    let client = reqwest13::Client::builder()
        .redirect(reqwest13::redirect::Policy::none())
        .build()
        .ok()?;
    let token = authenticated_token(&client, &auth).await?;
    offered_by_any(&client, &auth.organizations, &token, |org| {
        format!("https://{org}.norisessions.com")
    })
    .await
}

/// `Some(true)` when any organization has Nori TV on, `Some(false)` when all
/// of them answered that it is off, and `None` otherwise.
async fn offered_by_any(
    client: &reqwest13::Client,
    organizations: &[String],
    token: &str,
    origin: impl Fn(&str) -> String,
) -> Option<bool> {
    let mut all_answered = true;
    // The organization becomes part of the host the sign-in is sent to.
    for org in organizations.iter().filter(|org| is_host_label(org)) {
        match reported_by(client, &origin(org), token).await {
            Ok(Some(true)) => return Some(true),
            Ok(Some(false)) => {}
            Ok(None) => all_answered = false,
            Err(error) => {
                debug!("could not ask {org} about Nori TV: {}", error.without_url());
                all_answered = false;
            }
        }
    }
    all_answered.then_some(false)
}

async fn reported_by(
    client: &reqwest13::Client,
    origin: &str,
    token: &str,
) -> Result<Option<bool>, reqwest13::Error> {
    let features = client
        .get(format!("{origin}/api/config/features"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(5))
        .send()
        .await?
        .error_for_status()?
        .json::<Features>()
        .await?;
    Ok(features.integration_nori_tv)
}

fn is_host_label(org: &str) -> bool {
    !org.is_empty()
        && org.len() <= 63
        && !org.starts_with('-')
        && !org.ends_with('-')
        && org
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn read_cached_answer(nori_home: &Path) -> bool {
    std::fs::read_to_string(nori_home.join(CACHE_FILENAME))
        .ok()
        .and_then(|raw| serde_json::from_str::<CachedAnswer>(&raw).ok())
        .is_some_and(|answer| answer.offered)
}

fn write_cached_answer(nori_home: &Path, offered: bool) -> anyhow::Result<()> {
    std::fs::create_dir_all(nori_home)?;
    let temp = nori_home.join(format!(".{CACHE_FILENAME}.{}.tmp", std::process::id()));
    std::fs::write(&temp, serde_json::to_vec(&CachedAnswer { offered })?)?;
    std::fs::rename(&temp, nori_home.join(CACHE_FILENAME))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Read;
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;
    use pretty_assertions::assert_eq;

    /// Answer one request with `status` and `body`, and return its origin and
    /// a handle to the request it got.
    fn serve(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let origin = format!("http://{}", listener.local_addr().expect("address"));
        let response = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let request = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).expect("read");
                assert!(read > 0, "request ended early");
                request.extend_from_slice(&chunk[..read]);
            }
            stream.write_all(response.as_bytes()).expect("write");
            String::from_utf8(request).expect("utf-8 request")
        });
        (origin, request)
    }

    async fn answer_from(servers: &[(&str, &str)]) -> Option<bool> {
        let mut origins = HashMap::new();
        let mut organizations = Vec::new();
        for (index, (status, body)) in servers.iter().enumerate() {
            let org = format!("org-{index}");
            origins.insert(org.clone(), serve(status, body).0);
            organizations.push(org);
        }
        offered_by_any(&reqwest13::Client::new(), &organizations, "token", |org| {
            origins[org].clone()
        })
        .await
    }

    #[tokio::test]
    async fn asks_the_features_endpoint_as_the_signed_in_person() {
        let (origin, request) = serve("200 OK", r#"{"integrationNoriTv":true}"#);
        let answer = offered_by_any(
            &reqwest13::Client::new(),
            &["acme".to_string()],
            "id-token",
            |_| origin.clone(),
        )
        .await;
        assert_eq!(answer, Some(true));
        let request = request.join().expect("request");
        assert!(request.starts_with("GET /api/config/features HTTP/1.1\r\n"));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer id-token\r\n")
        );
    }

    #[tokio::test]
    async fn one_organization_with_the_flag_on_is_enough() {
        let on = ("200 OK", r#"{"integrationNoriTv":true}"#);
        let off = ("200 OK", r#"{"integrationNoriTv":false}"#);
        let failing = ("503 Service Unavailable", "{}");
        assert_eq!(answer_from(&[off, on]).await, Some(true));
        assert_eq!(answer_from(&[failing, on]).await, Some(true));
        assert_eq!(answer_from(&[off, off]).await, Some(false));
    }

    #[tokio::test]
    async fn gives_no_answer_when_a_server_does_not_say() {
        let off = ("200 OK", r#"{"integrationNoriTv":false}"#);
        let older = ("200 OK", r#"{"voiceConversations":true}"#);
        let refused = ("401 Unauthorized", "{}");
        assert_eq!(answer_from(&[off, older]).await, None);
        assert_eq!(answer_from(&[refused, off]).await, None);
    }

    #[tokio::test]
    async fn never_sends_the_sign_in_to_a_host_built_from_a_bad_name() {
        let organizations =
            ["evil.example/", "a.b", "user@host", "", "-x", "x-"].map(str::to_string);
        let answer = offered_by_any(&reqwest13::Client::new(), &organizations, "token", |org| {
            panic!("asked {org}")
        })
        .await;
        assert_eq!(answer, Some(false));
    }

    #[tokio::test]
    async fn is_not_offered_without_a_human_sign_in() {
        let home = tempfile::tempdir().expect("tempdir");
        assert_eq!(check(Some(home.path())).await, Some(false));
        std::fs::write(
            home.path().join(".nori-config.json"),
            r#"{"auth":{"username":"nori-service:acme","refreshToken":"r","organizations":["acme"]}}"#,
        )
        .expect("write config");
        assert_eq!(check(Some(home.path())).await, Some(false));
    }

    #[test]
    fn remembers_the_last_answer() {
        let home = tempfile::tempdir().expect("tempdir");
        assert!(!read_cached_answer(home.path()));
        write_cached_answer(home.path(), true).expect("write");
        assert!(read_cached_answer(home.path()));
        write_cached_answer(home.path(), false).expect("write");
        assert!(!read_cached_answer(home.path()));
    }
}
