//! Real MCP configuration goes through Pi, never a shell or a desktop-owned copy.
use std::path::Path;
const INVALID: &str = "settings.mcp.invalid_address";
const EXISTS: &str = "settings.mcp.exists";
const FAILED: &str = "settings.mcp.operation_failed";

const LOGIN_FAILED: &str = "settings.mcp.login_failed";
/// Pi finished the flow, but no stored tokens could be confirmed.
pub(super) const LOGIN_PENDING: &str = "settings.connector.login_pending";
/// Larger credential files are not read.
const AUTH_LIMIT: u64 = 1 << 20;
pub(super) const INVALID_OAUTH: &str = "settings.connector.invalid_oauth";

/// A pre-registered OAuth client for servers without dynamic client
/// registration (Google, Slack). The secret has no Debug or Display: it only
/// reaches Pi's argv, never a dialog, status, log or error.
pub(super) struct OAuthClient {
    pub id: String,
    secret: Option<String>,
}

impl OAuthClient {
    /// Both fields empty keeps plain registration. The secret is Pi's literal
    /// value or exactly `${NAME}`: any other `$` expands and `!` runs a command.
    /// A leading `-` would reach Pi as an option such as `-h`.
    pub(super) fn new(id: &str, secret: &str) -> Result<Option<Self>, &'static str> {
        let (id, secret) = (id.trim(), secret.trim());
        if id.is_empty() && secret.is_empty() {
            return Ok(None);
        }
        let valid_id = id.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && id.len() <= 256
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        let env = |name: &str| {
            name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        };
        let valid_secret = secret.len() <= 512
            && !secret.chars().any(char::is_control)
            && !secret.starts_with(['!', '-'])
            && (!secret.contains('$')
                || secret
                    .strip_prefix("${")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .is_some_and(env));
        if !valid_id || !valid_secret {
            return Err(INVALID_OAUTH);
        }
        Ok(Some(Self {
            id: id.to_owned(),
            secret: (!secret.is_empty()).then(|| secret.to_owned()),
        }))
    }

    pub(super) fn has_secret(&self) -> bool {
        self.secret.is_some()
    }
}

fn valid_name(name: &str) -> bool {
    name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !matches!(name, "constructor" | "prototype" | "__proto__")
}

// Accept public endpoint syntax only. No user info, tokens in queries, shell
// expressions, environment expansion or IP literals in the setup form.
pub(super) fn validate(name: &str, url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or_default();
    valid_name(name)
        && url.len() <= 2048
        && host.len() <= 253
        && url[8..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-~".contains(&b))
        && host
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()))
        && host.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && !rest.split('/').any(|segment| matches!(segment, "." | ".."))
}

pub(super) fn servers(path: &Path) -> Result<serde_json::Value, &'static str> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(serde_json::json!({})),
        Err(_) => return Err(FAILED),
    };
    let mut config: serde_json::Value = serde_json::from_slice(&raw).map_err(|_| FAILED)?;
    let entries = config
        .as_object_mut()
        .ok_or(FAILED)?
        .remove("mcpServers")
        .ok_or(FAILED)?;
    for server in entries.as_object().ok_or(FAILED)?.values() {
        let fields = server.as_object().ok_or(FAILED)?;
        if fields.get("enabled").is_some_and(|flag| !flag.is_boolean()) {
            return Err(FAILED);
        }
        if server["enabled"] != false
            && !["command", "url"].iter().any(|key| {
                server[*key]
                    .as_str()
                    .is_some_and(|value| !value.trim().is_empty())
            })
        {
            return Err(FAILED);
        }
    }
    Ok(entries)
}

fn available(path: &Path, name: &str) -> Result<(), &'static str> {
    if servers(path)?.get(name).is_some() {
        Err(EXISTS)
    } else {
        Ok(())
    }
}

fn local_spec(agent: &Path) -> Result<pi_rpc::LaunchSpec, &'static str> {
    if !agent.is_absolute()
        || agent != pi_rpc::resolve_homes().agent
        || !matches!(
            crate::features::backend::saved(),
            gentle_core::backend::Backend::Local
        )
    {
        return Err(FAILED);
    }
    let cwd = crate::shared::data_dir::app().ok_or(FAILED)?;
    pi_rpc::resolve_backend(&cwd).map_err(|_| FAILED)
}

// Older Gentle Shell launchers prepend extension flags before `mcp`, so Pi
// fails to recognize the subcommand. Use the same Pi and home as sign-in.
fn cli(agent: &Path, spec: pi_rpc::LaunchSpec) -> Result<std::process::Command, &'static str> {
    let package = pi_rpc::pi_package(&spec).map_err(|_| FAILED)?;
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(package.join("package.json")).map_err(|_| FAILED)?)
            .map_err(|_| FAILED)?;
    let entry = Path::new(meta["bin"]["pi"].as_str().ok_or(FAILED)?);
    if !entry.components().all(|part| {
        matches!(
            part,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) || !package.join(entry).is_file()
    {
        return Err(FAILED);
    }
    let node = match spec.bundled {
        Some(bundle) => bundle.node,
        None => pi_rpc::resolve_node(&spec.cwd).map_err(|_| FAILED)?,
    };
    let mut command = pi_rpc::command(node);
    command
        .arg(package.join(entry))
        .arg("mcp")
        .current_dir(spec.cwd)
        .envs(spec.env)
        .env("PI_CODING_AGENT_DIR", agent)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    Ok(command)
}

// Each value is its own argv element; Pi stores them under `oauth`.
fn add_args<'a>(name: &'a str, url: &'a str, oauth: Option<&'a OAuthClient>) -> Vec<&'a str> {
    let mut args = vec!["add", name, "--url", url];
    if let Some(client) = oauth {
        args.extend(["--oauth-client-id", &client.id]);
        if let Some(secret) = &client.secret {
            args.extend(["--oauth-client-secret", secret]);
        }
    }
    args
}

fn stored(entries: &serde_json::Value, name: &str, url: &str, oauth: Option<&OAuthClient>) -> bool {
    let entry = &entries[name];
    entry["url"] == url
        && oauth.is_none_or(|client| {
            entry["oauth"]["clientId"] == client.id.as_str()
                && entry["oauth"]["clientSecret"].as_str() == client.secret.as_deref()
        })
}

pub(super) fn register(
    agent: &Path,
    name: &str,
    url: &str,
    oauth: Option<&OAuthClient>,
) -> Result<(), &'static str> {
    if !validate(name, url) {
        return Err(INVALID);
    }
    let path = agent.join("mcp.json");
    let mut command = cli(agent, local_spec(agent)?)?;
    // Pi add replaces a same-name entry, including a disabled one.
    available(&path, name)?;
    if command
        .args(add_args(name, url, oauth))
        .status()
        .is_ok_and(|status| status.success())
        && stored(&servers(&path)?, name, url, oauth)
    {
        Ok(())
    } else {
        Err(FAILED)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Endpoint {
    pub host: String,
    digest: [u8; 32],
}

impl Endpoint {
    pub(super) fn new(name: &str, url: &str) -> Option<Self> {
        use sha2::{Digest, Sha256};
        validate(name, url).then(|| Self {
            host: url[8..].split('/').next().unwrap_or_default().to_owned(),
            digest: Sha256::digest(url.as_bytes()).into(),
        })
    }
}

/// The registered URL when the entry still matches the confirmed endpoint.
fn check_login(path: &Path, name: &str, expected: &Endpoint) -> Result<String, &'static str> {
    let entries = servers(path)?;
    let server = &entries[name];
    let url = server["url"].as_str().unwrap_or_default();
    if server.get("enabled").is_some_and(|flag| flag != true)
        || server.get("command").is_some()
        || Endpoint::new(name, url).as_ref() != Some(expected)
    {
        return Err(INVALID);
    }
    Ok(url.to_owned())
}

#[cfg(test)]
fn signed_in(path: &Path, name: &str, url: &str) -> bool {
    matches!(token_digest(path, name, url), Ok(Some(_)))
}

/// Fingerprint only Pi's stored access and refresh
/// token for the server, found like Pi does: `mcp__<name>|<url>` first, then
/// the legacy key by URL alone. Token values never leave this function.
fn token_digest(path: &Path, name: &str, url: &str) -> Result<Option<[u8; 32]>, ()> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    if !validate(name, url) {
        return Err(());
    }
    // Pi keys by `String(new URL(url))`: lowercase host, `/` for an empty path.
    let rest = &url[8..];
    let (host, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let url = format!("https://{}/{tail}", host.to_ascii_lowercase());
    let mut raw = Vec::new();
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    if file.take(AUTH_LIMIT + 1).read_to_end(&mut raw).is_err() || raw.len() as u64 > AUTH_LIMIT {
        return Err(());
    }
    let states = serde_json::from_slice::<serde_json::Value>(&raw).map_err(|_| ())?;
    let key = format!("mcp__{}|{url}", name.replace('-', "_"));
    let state = match &states[key.as_str()] {
        serde_json::Value::Null => &states[url.as_str()],
        state => state,
    };
    let tokens = ["access_token", "refresh_token"]
        .map(|field| state["tokens"][field].as_str().filter(|t| !t.is_empty()));
    Ok(tokens
        .iter()
        .any(Option::is_some)
        .then(|| Sha256::digest(serde_json::to_vec(&tokens).expect("string tokens")).into()))
}

fn login_command(
    agent: &Path,
    name: &str,
    expected: &Endpoint,
    spec: pi_rpc::LaunchSpec,
) -> Result<std::process::Command, &'static str> {
    let Some(bundle) = &spec.bundled else {
        // Non-bundled installations retain the CLI, never private runtime imports.
        let mut command = cli(agent, spec)?;
        command.args(["login", name, "--timeout", "300"]);
        return Ok(command);
    };
    // pi_package follows Node's ancestor lookup. Never import an installation
    // above the active bundle's node_modules, even for an incomplete bundle.
    let modules = bundle.package.parent().ok_or(LOGIN_FAILED)?;
    let package = pi_rpc::pi_package(&spec).map_err(|_| LOGIN_FAILED)?;
    if !bundle.node.is_absolute()
        || !modules.is_absolute()
        || !package
            .canonicalize()
            .map_err(|_| LOGIN_FAILED)?
            .starts_with(modules.canonicalize().map_err(|_| LOGIN_FAILED)?)
    {
        return Err(LOGIN_FAILED);
    }
    let digest: String = expected.digest.iter().map(|b| format!("{b:02x}")).collect();
    // Pi's CLI short-circuits on public tools/list. Run its explicit interactive
    // sign-in instead, with no shell, project config, or provider output.
    let mut command = pi_rpc::command(&bundle.node);
    command
        .current_dir(package)
        .envs(spec.env)
        .env("PI_CODING_AGENT_DIR", agent)
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("PI_PACKAGE_DIR")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .args(["--input-type=module", "--eval"])
        .arg(concat!(include_str!("mcp-login.mjs"), "\nawait main();"))
        .args(["--", name, &digest]);
    Ok(command)
}

pub(super) fn login(agent: &Path, name: &str, expected: &Endpoint) -> Result<(), &'static str> {
    let spec = local_spec(agent)?;
    let bundled = spec.bundled.is_some();
    let mut command = login_command(agent, name, expected, spec)?;
    run_login(agent, name, expected, bundled, || {
        command.status().is_ok_and(|status| status.success())
    })
}

fn run_login(
    agent: &Path,
    name: &str,
    expected: &Endpoint,
    bundled: bool,
    success: impl FnOnce() -> bool,
) -> Result<(), &'static str> {
    let url = check_login(&agent.join("mcp.json"), name, expected)?;
    let auth = agent.join("mcp-auth.json");
    // Only the bundled flow explicitly signs in even when tools/list is public.
    let before = (!bundled).then(|| token_digest(&auth, name, &url));
    if !success() {
        return Err(LOGIN_FAILED);
    }
    let url = check_login(&agent.join("mcp.json"), name, expected)?;
    let after = token_digest(&auth, name, &url);
    if matches!(after, Ok(Some(_))) && before.is_none_or(|old| old.is_ok() && old != after) {
        Ok(())
    } else {
        Err(LOGIN_PENDING)
    }
}

#[cfg(test)]
mod tests {
    use super::{EXISTS, FAILED, INVALID_OAUTH, OAuthClient, available, validate};

    fn client(id: &str, secret: &str) -> Result<Option<(String, bool)>, &'static str> {
        OAuthClient::new(id, secret).map(|c| c.map(|c| (c.id.clone(), c.secret.is_some())))
    }

    #[test]
    fn connector_oauth_client_accepts_google_ids_and_rejects_unsafe_values() {
        let google = "123-abc.apps.googleusercontent.com";
        assert_eq!(client("", ""), Ok(None));
        assert_eq!(client("  ", ""), Ok(None));
        assert_eq!(
            client(&format!(" {google} "), "GOCSPX-a_b.c~d"),
            Ok(Some((google.into(), true)))
        );
        assert_eq!(client(google, ""), Ok(Some((google.into(), false))));
        assert_eq!(
            client(google, "${GOOGLE_SECRET_2}"),
            Ok(Some((google.into(), true)))
        );
        assert_eq!(client(google, "${_S}"), Ok(Some((google.into(), true))));
        assert!(client(&"a".repeat(256), "").is_ok());
        assert!(client(google, &"s".repeat(512)).is_ok());
        for id in [
            "a b".to_owned(),
            "id;rm".into(),
            "ñ".into(),
            "i\nd".into(),
            "${ID}".into(),
            "a".repeat(257),
            "-h".into(),
            "--help".into(),
            " -abc".into(),
            ".abc".into(),
        ] {
            assert_eq!(client(&id, ""), Err(INVALID_OAUTH), "{id:?}");
        }
        for secret in ["-h", "--help", " -GOCSPX"] {
            assert_eq!(client(google, secret), Err(INVALID_OAUTH), "{secret:?}");
        }
        assert_eq!(client(google, "  "), Ok(Some((google.into(), false))));
        assert!(
            OAuthClient::new(google, " GOCSPX-x ")
                .unwrap()
                .is_some_and(|c| c.secret.as_deref() == Some("GOCSPX-x"))
        );
        for secret in [
            "!echo secret".to_owned(),
            "a\nb".into(),
            "a\tb".into(),
            "a\u{7f}".into(),
            "${lower}".into(),
            "${1A}".into(),
            "${A}b".into(),
            "pre${A}".into(),
            "$HOME".into(),
            "a$b".into(),
            "${}".into(),
            "s".repeat(513),
        ] {
            assert_eq!(client(google, &secret), Err(INVALID_OAUTH), "{secret:?}");
        }
        assert_eq!(client("", "GOCSPX-secret"), Err(INVALID_OAUTH));
    }

    #[test]
    fn connector_oauth_secret_rejects_every_pi_expansion_form() {
        let id = "123-abc.apps.googleusercontent.com";
        for secret in [
            "!x", " !x", "  !x  ", "$X", "$$", "$!", "$", "x$", "${X}y", "x${X}", "${x}", "${}",
            "${X", "$ {X}", "${X Y}", "${X}${Y}", "$${X}",
        ] {
            assert_eq!(
                OAuthClient::new(id, secret).map(|c| c.is_some()),
                Err(INVALID_OAUTH),
                "{secret:?}"
            );
        }
        for secret in ["${X}", " ${GOOGLE_SECRET} ", "${_1}", "GOCSPX-x!"] {
            assert!(
                OAuthClient::new(id, secret).is_ok_and(|c| c.is_some()),
                "{secret:?}"
            );
        }
    }

    #[test]
    fn connector_passes_oauth_client_as_separate_arguments() {
        let url = "https://gmailmcp.googleapis.com/mcp/v1";
        assert_eq!(
            super::add_args("mail", url, None),
            ["add", "mail", "--url", url]
        );
        let id = OAuthClient::new("123-abc", "").unwrap();
        assert_eq!(
            super::add_args("mail", url, id.as_ref()),
            ["add", "mail", "--url", url, "--oauth-client-id", "123-abc"]
        );
        let full = OAuthClient::new("123-abc", "GOCSPX x").unwrap();
        assert_eq!(
            super::add_args("mail", url, full.as_ref()),
            [
                "add",
                "mail",
                "--url",
                url,
                "--oauth-client-id",
                "123-abc",
                "--oauth-client-secret",
                "GOCSPX x"
            ]
        );
    }

    #[test]
    fn connector_confirms_the_stored_oauth_client_after_registration() {
        let url = "https://gmailmcp.googleapis.com/mcp/v1";
        let entries = serde_json::json!({
            "plain": {"url": url},
            "mail": {"url": url, "oauth": {"clientId": "123-abc", "clientSecret": "s"}},
        });
        let full = OAuthClient::new("123-abc", "s").unwrap();
        let other = OAuthClient::new("123-abc", "t").unwrap();
        let id = OAuthClient::new("123-abc", "").unwrap();
        assert!(super::stored(&entries, "plain", url, None));
        assert!(super::stored(&entries, "mail", url, full.as_ref()));
        assert!(!super::stored(&entries, "mail", url, other.as_ref()));
        assert!(!super::stored(&entries, "mail", url, id.as_ref()));
        assert!(!super::stored(&entries, "plain", url, full.as_ref()));
        assert!(!super::stored(
            &entries,
            "mail",
            "https://other.invalid/mcp",
            full.as_ref()
        ));
    }

    #[test]
    fn connector_login_accepts_an_entry_with_an_oauth_client() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("mcp.json");
        let config = r#"{"mcpServers":{"mail":{"url":"https://gmailmcp.googleapis.com/mcp/v1","oauth":{"clientId":"123-abc.apps.googleusercontent.com","clientSecret":"${GOOGLE_SECRET}"}}}}"#;
        std::fs::write(&path, config).unwrap();
        let endpoint =
            super::Endpoint::new("mail", "https://gmailmcp.googleapis.com/mcp/v1").unwrap();
        assert_eq!(
            super::check_login(&path, "mail", &endpoint),
            Ok("https://gmailmcp.googleapis.com/mcp/v1".to_owned())
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), config);
    }

    #[test]
    fn successful_login_exit_still_needs_tokens_for_the_confirmed_server() {
        let dir = crate::TestDir::new();
        let config = dir.0.join("mcp.json");
        let url = "https://mail.example.org/mcp";
        let endpoint = super::Endpoint::new("mail", url).unwrap();
        let result = || super::run_login(&dir.0, "mail", &endpoint, true, || true);
        let entry = serde_json::json!({"mcpServers": {"mail": {"url": url}}});
        std::fs::write(&config, entry.to_string()).unwrap();
        assert_eq!(result(), Err(super::LOGIN_PENDING));
        let state = serde_json::json!({
            format!("mcp__mail|{url}"): {"tokens": {"access_token": "fixture"}}
        });
        std::fs::write(dir.0.join("mcp-auth.json"), state.to_string()).unwrap();
        assert_eq!(result(), Ok(()));
        std::fs::write(config, r#"{"mcpServers":{}}"#).unwrap();
        assert_eq!(result(), Err(super::INVALID));
    }

    #[test]
    fn public_tools_list_cli_success_with_unchanged_tokens_is_pending() {
        let dir = crate::TestDir::new();
        let url = "https://mail.example.org/mcp";
        let endpoint = super::Endpoint::new("mail", url).unwrap();
        let entry = serde_json::json!({"mcpServers": {"mail": {"url": url}}});
        std::fs::write(dir.0.join("mcp.json"), entry.to_string()).unwrap();
        let auth = dir.0.join("mcp-auth.json");
        let stale =
            r#"{"mcp__mail|https://mail.example.org/mcp":{"tokens":{"access_token":"stale"}}}"#;
        std::fs::write(&auth, stale).unwrap();
        let result = super::run_login(&dir.0, "mail", &endpoint, false, || true);
        assert_eq!(std::fs::read_to_string(auth).unwrap(), stale);
        assert_eq!(result, Err(super::LOGIN_PENDING));
    }

    #[test]
    fn connector_login_requires_stored_tokens() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("mcp-auth.json");
        let url = "https://gmailmcp.googleapis.com/mcp/v1";
        let key = format!("mcp__g_mail|{url}");
        assert!(!super::signed_in(&path, "g-mail", url), "missing file");
        let cases = [
            ("{}".to_owned(), false),
            (serde_json::json!({ &key: {} }).to_string(), false),
            (serde_json::json!({ &key: {"tokens": null} }).to_string(), false),
            (
                serde_json::json!({ &key: {"tokens": {"access_token": ""}} }).to_string(),
                false,
            ),
            (
                serde_json::json!({ &key: {"tokens": {"access_token": 1}} }).to_string(),
                false,
            ),
            (
                serde_json::json!({ &key: {"tokens": {"access_token": "a"}} }).to_string(),
                true,
            ),
            (
                serde_json::json!({ &key: {"tokens": {"refresh_token": "r"}} }).to_string(),
                true,
            ),
            // Another server sharing the URL, or a different URL, is not this one.
            (
                serde_json::json!({ format!("mcp__other|{url}"): {"tokens": {"access_token": "a"}} })
                    .to_string(),
                false,
            ),
            (
                serde_json::json!({ "mcp__g_mail|https://other.invalid/": {"tokens": {"access_token": "a"}} })
                    .to_string(),
                false,
            ),
        ];
        for (content, expected) in cases {
            std::fs::write(&path, &content).unwrap();
            assert_eq!(
                super::signed_in(&path, "g-mail", url),
                expected,
                "{content}"
            );
        }
        assert!(!super::signed_in(&path, "g mail", url), "invalid name");
    }

    #[test]
    fn connector_login_reads_legacy_and_normalized_keys() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("mcp-auth.json");
        let tokens = serde_json::json!({"tokens": {"access_token": "a"}});
        let url = "https://gmailmcp.googleapis.com/mcp/v1";
        std::fs::write(&path, serde_json::json!({ url: tokens }).to_string()).unwrap();
        assert!(super::signed_in(&path, "mail", url), "legacy url-only key");
        // Pi prefers the named key even when it holds no tokens.
        std::fs::write(
            &path,
            serde_json::json!({ url: tokens, format!("mcp__mail|{url}"): {"clientInformation": {}} })
                .to_string(),
        )
        .unwrap();
        assert!(!super::signed_in(&path, "mail", url));
        // `new URL` lowercases the host and adds `/` to an empty path.
        std::fs::write(
            &path,
            serde_json::json!({ "mcp__mail|https://mcp.example.org/": tokens }).to_string(),
        )
        .unwrap();
        assert!(super::signed_in(&path, "mail", "https://MCP.Example.org"));
    }

    #[test]
    fn connector_login_ignores_malformed_or_oversized_credentials() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("mcp-auth.json");
        let url = "https://gmailmcp.googleapis.com/mcp/v1";
        let valid =
            serde_json::json!({ format!("mcp__mail|{url}"): {"tokens": {"access_token": "a"}} })
                .to_string();
        for content in ["", "broken", "[]", "null", &valid[..valid.len() - 1]] {
            std::fs::write(&path, content).unwrap();
            assert!(!super::signed_in(&path, "mail", url), "{content:?}");
        }
        let limit = usize::try_from(super::AUTH_LIMIT).unwrap();
        let padded = |size: usize| format!("{valid}{}", " ".repeat(size - valid.len()));
        std::fs::write(&path, padded(limit)).unwrap();
        assert!(super::signed_in(&path, "mail", url), "exactly at the limit");
        std::fs::write(&path, padded(limit + 1)).unwrap();
        assert!(!super::signed_in(&path, "mail", url), "over the limit");
    }

    #[test]
    fn connector_rejects_retargeted_login_before_launch() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("mcp.json");
        let changed = r#"{"mcpServers":{"mail":{"url":"https://other.invalid/mcp"}}}"#;
        std::fs::write(&path, changed).unwrap();
        assert_eq!(
            super::check_login(
                &path,
                "mail",
                &super::Endpoint::new("mail", "https://example.invalid/mcp").unwrap()
            ),
            Err(super::INVALID)
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), changed);
    }

    #[test]
    fn connector_only_accepts_a_literal_name_and_public_https_endpoint() {
        assert!(validate("team-chat_2", "https://mcp.example.org/v1/tools"));
        for name in [
            "",
            "--local",
            "../name",
            "a && b",
            "bad\nname",
            "__proto__",
            "constructor",
        ] {
            assert!(!validate(name, "https://example.org/mcp"));
        }
        for url in [
            "http://example.org",
            "https://local",
            "https://127.0.0.1/mcp",
            "https://example.org?key=example",
            "https://example.org#fragment",
            "https://user@example.org",
            "https://example.org/\n",
            "https://example.org/${VARIABLE}",
        ] {
            assert!(!validate("mail", url));
        }
    }

    #[test]
    fn connector_never_replaces_a_disabled_server_or_a_broken_file() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("mcp.json");
        assert_eq!(available(&path, "new"), Ok(()));
        for (config, error) in [
            (r#"{"mcpServers":{"mail":{"enabled":false}}}"#, EXISTS),
            ("broken", FAILED),
            (r#"{"mcpServers":false}"#, FAILED),
            (r#"{"mcpServers":{"broken":null}}"#, FAILED),
            (
                r#"{"mcpServers":{"broken":{"enabled":"false","command":"fixture"}}}"#,
                FAILED,
            ),
            (r#"{"mcpServers":{"broken":{}}}"#, FAILED),
        ] {
            std::fs::write(&path, config).unwrap();
            assert_eq!(available(&path, "mail"), Err(error));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), config);
        }
    }
}
