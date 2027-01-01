use serde::Serialize;
use serde_json::{json, Value as V};
use std::{
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn setpriority(which: i32, who: u32, value: i32) -> i32;
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Issue {
    pub kind: &'static str,
    pub text: String,
}

pub fn issue(kind: &'static str, text: &str) -> Issue {
    Issue { kind, text: text.into() }
}

pub fn explain(output: &str) -> Issue {
    let text = output.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["usage limit", "usage_limit", "usagelimit"]) {
        let when: String = output.split_once("try again at ").map(|(_, rest)| {
            rest.chars().take_while(|c| c.is_ascii_alphanumeric() || " :,".contains(*c)).take(32).collect()
        }).unwrap_or_default();
        let when = when.trim();
        let next = if when.is_empty() { "Retry after it resets.".into() } else { format!("Retry after {when}.") };
        return issue("limit", &format!("Your Codex usage limit is reached. {next}"));
    }
    if has(&["not logged in", "401 unauthorized", "codex login", "refresh token"]) {
        return issue("signin", "Codex is signed out. Connect it in Settings › Analysis.");
    }
    if has(&["newer version of codex", "unexpected argument", "unknown feature"]) {
        return issue("old", "This version of Codex is too old. Update it, then retry.");
    }
    if has(&["model is not supported", "model_not_found", "do not have access to it", "model does not exist"]) {
        return issue("model", "Your Codex account has no model for this review.");
    }
    if has(&["stream disconnected", "error sending request", "waiting for network", "connection", "dns", "network"]) {
        return issue("offline", "Codex cannot be reached. Check the connection, then retry.");
    }
    issue("codex", "Codex stopped before it answered. Retry.")
}

pub fn search(path: &Path) -> std::ffi::OsString {
    let real = fs::canonicalize(path).ok();
    let mut folders: Vec<PathBuf> = [Some(path), real.as_deref()].into_iter().flatten().filter_map(Path::parent).map(PathBuf::from).collect();
    folders.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    std::env::join_paths(folders).unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into())
}

pub fn gentle() {
    unsafe {
        setpriority(0, 0, 10);
        setpriority(4, 0, 0x1000);
    }
}

fn command(path: &Path, args: &[String], at: &Path, quiet: bool) -> Command {
    let mut command = Command::new(path);
    command.args(args).current_dir(at).env_clear().env("PATH", search(path));
    for name in ["HOME", "USER", "LOGNAME", "TMPDIR", "CODEX_HOME"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if quiet {
        unsafe {
            command.pre_exec(|| {
                gentle();
                Ok(())
            })
        };
    }
    command
}

fn missing() -> Issue {
    issue("missing", "Codex is not installed on this Mac.")
}

fn end(child: &mut Child, gently: bool) {
    let group = -(child.id() as i32);
    if gently {
        unsafe { kill(group, 15) };
        let start = Instant::now();
        while matches!(child.try_wait(), Ok(None)) && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(20));
        }
    }
    unsafe { kill(group, 9) };
    let _ = child.wait();
}

pub struct Call<'a> {
    pub path: Option<&'a Path>,
    pub args: &'a [String],
    pub at: &'a Path,
    pub input: &'a str,
    pub limit: Duration,
    pub quiet: bool,
}

pub fn call(call: &Call, cancel: &AtomicBool) -> Result<(bool, String), Issue> {
    let path = call.path.ok_or_else(missing)?;
    let mut child = command(path, call.args, call.at, call.quiet).spawn().map_err(|_| missing())?;
    let (mut feed, text) = (child.stdin.take().unwrap(), call.input.to_string());
    thread::spawn(move || feed.write_all(text.as_bytes()));
    let collect = |stream: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut bytes = vec![];
            let _ = stream.take(8 << 20).read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let (out, err) = (collect(Box::new(child.stdout.take().unwrap())), collect(Box::new(child.stderr.take().unwrap())));
    let start = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.success()),
            Ok(None) if cancel.load(Ordering::Relaxed) => break Err(issue("canceled", "")),
            Ok(None) if start.elapsed() > call.limit => break Err(issue("timeout", "Codex did not answer in time. Retry when it is less busy.")),
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(_) => break Err(explain("")),
        }
    };
    end(&mut child, ended.is_err());
    let mut text = out.join().unwrap_or_default();
    text.push('\n');
    text.push_str(&err.join().unwrap_or_default());
    Ok((ended?, text))
}

pub struct Talk {
    child: Child,
    feed: ChildStdin,
    lines: Receiver<V>,
    until: Instant,
    number: u64,
}

impl Drop for Talk {
    fn drop(&mut self) {
        end(&mut self.child, false);
    }
}

impl Talk {
    pub fn new(path: &Path, args: &[String], at: &Path, limit: Duration) -> Result<Self, Issue> {
        let mut child = command(path, args, at, true).spawn().map_err(|_| missing())?;
        let feed = child.stdin.take().unwrap();
        let (tell, lines) = channel();
        let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        thread::spawn(move || {
            for line in BufReader::new(out.take(8 << 20)).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line) {
                    if tell.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        thread::spawn(move || std::io::copy(&mut err.take(8 << 20), &mut std::io::sink()));
        Ok(Self { child, feed, lines, until: Instant::now() + limit, number: 0 })
    }

    pub fn tell(&mut self, method: &str) -> Option<()> {
        writeln!(self.feed, "{}", json!({"method": method})).ok()
    }

    pub fn ask(&mut self, method: &str, words: V, cancel: &AtomicBool) -> Result<V, Issue> {
        self.number += 1;
        let id = self.number;
        writeln!(self.feed, "{}", json!({"id": id, "method": method, "params": words})).map_err(|_| issue("old", ""))?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(issue("canceled", ""));
            }
            if Instant::now() > self.until {
                return Err(issue("timeout", ""));
            }
            match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(mut line) if line["id"] == id => {
                    if line["error"].is_null() {
                        return Ok(line["result"].take());
                    }
                    let unknown = matches!(line["error"]["code"].as_i64(), Some(-32601 | -32600));
                    return Err(if unknown { issue("old", "") } else { explain(line["error"]["message"].as_str().unwrap_or_default()) });
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(issue("old", "")),
            }
        }
    }
}

pub struct Folder(pub PathBuf);
impl Folder {
    pub fn new(files: &[(&str, &str)]) -> std::io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!("nu-second-{}-{nanos}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        DirBuilder::new().mode(0o700).create(&path)?;
        let folder = Self(path);
        for part in ["empty", "store"] {
            fs::create_dir(folder.0.join(part))?;
        }
        for (name, text) in files {
            fs::write(folder.0.join(name), text)?;
        }
        Ok(folder)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn kept() -> Option<&'static str> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".codex")))?;
    login(&fs::read_to_string(home.join("config.toml")).ok()?)
}

pub fn login(text: &str) -> Option<&'static str> {
    text.lines().map(str::trim).take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("cli_auth_credentials_store")?.trim_start().strip_prefix('='))
        .and_then(|value| {
            let value = value.split('#').next().unwrap_or_default().trim().trim_matches(['"', '\'']);
            ["file", "keyring", "auto"].into_iter().find(|known| *known == value)
        })
}

pub fn settings(folder: &Path) -> Vec<String> {
    let mut list = vec![
        "approval_policy=\"never\"".to_string(), "sandbox_mode=\"read-only\"".into(), "web_search=\"disabled\"".into(),
        "history.persistence=\"none\"".into(), "analytics.enabled=false".into(), "check_for_update_on_startup=false".into(),
        "project_doc_max_bytes=0".into(), "skills.include_instructions=false".into(), "notify=[]".into(),
        format!("log_dir={}", json!(folder.join("store"))),
    ];
    list.extend(kept().map(|value| format!("cli_auth_credentials_store=\"{value}\"")));
    list
}

pub const MUST: [&str; 6] = ["apps", "plugins", "shell_tool", "unified_exec", "multi_agent", "hooks"];
pub const MAY: [&str; 13] = ["code_mode_host", "browser_use", "computer_use", "image_generation", "view_image", "goals", "tool_suggest",
    "unbounded_connection_retries", "fast_mode", "memories", "daemon_auto_start", "remote_plugin", "personality"];

pub fn arguments(folder: &Path, model: Option<&str>, effort: Option<&str>, without: &[String]) -> Vec<String> {
    let mut args: Vec<String> = ["exec", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check",
        "--sandbox", "read-only", "--color", "never", "--json"].map(String::from).into();
    if !without.iter().any(|name| name == "--no-subagents") {
        args.push("--no-subagents".into());
    }
    if let Some(model) = model {
        args.extend(["--model".into(), model.into()]);
    }
    let mut list = settings(folder);
    list.extend(effort.map(|effort| format!("model_reasoning_effort=\"{effort}\"")));
    list.push(format!("model_instructions_file={}", json!(folder.join("brief.txt"))));
    list.extend(["permissions_instructions", "apps_instructions", "collaboration_mode_instructions", "environment_context"].map(|name| format!("include_{name}=false")));
    args.extend(list.into_iter().flat_map(|setting| ["-c".into(), setting]));
    let names = MUST.iter().chain(MAY.iter().filter(|name| !without.iter().any(|gone| gone == *name)));
    args.extend(names.flat_map(|name| ["--disable".to_string(), name.to_string()]));
    args.extend(["--cd".into(), folder.join("empty").to_string_lossy().into(),
        "--output-schema".into(), folder.join("schema.json").to_string_lossy().into(), "-".into()]);
    args
}

pub fn unknown(output: &str) -> Option<String> {
    let text = output.to_lowercase();
    let names = MAY.iter().map(|name| (*name, name.to_string())).chain([("--no-subagents", "--no-subagents".into())]);
    let line = text.lines().find(|line| ["unknown feature", "unexpected argument"].iter().any(|word| line.contains(word)))?;
    names.into_iter().find(|(name, _)| line.contains(name)).map(|(_, name)| name)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub read: u64,
    pub cached: u64,
    pub wrote: u64,
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, other: Self) {
        self.read += other.read;
        self.cached += other.cached;
        self.wrote += other.wrote;
    }
}

pub struct Reply {
    pub text: String,
    pub count: Count,
}

pub fn count(output: &str) -> Count {
    let turns: Vec<V> = output.lines().filter_map(|row| serde_json::from_str(row).ok()).filter(|event: &V| event["type"] == "turn.completed").collect();
    let sum = |name: &str| turns.iter().filter_map(|event| event["usage"][name].as_u64()).sum();
    let read = sum("input_tokens");
    Count { read, cached: sum("cached_input_tokens").min(read), wrote: sum("output_tokens") }
}

pub fn answer(output: &str) -> Result<Reply, Issue> {
    const CALM: [&str; 5] = ["agent_message", "reasoning", "error", "todo_list", "plan"];
    let events: Vec<V> = output.lines().filter_map(|row| serde_json::from_str(row).ok()).collect();
    if events.iter().any(|event| event["type"] == "turn.failed") {
        return Err(explain(output));
    }
    if events.iter().any(|event| event["item"]["type"].as_str().is_some_and(|kind| !CALM.contains(&kind))) {
        return Err(issue("tool", ""));
    }
    let text = events.iter().rfind(|event| event["type"] == "item.completed" && event["item"]["type"] == "agent_message")
        .and_then(|event| event["item"]["text"].as_str()).unwrap_or_default().to_string();
    Ok(Reply { text, count: count(output) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_login_store_is_read_from_the_settings() {
        assert_eq!(login("model = \"x\"\ncli_auth_credentials_store = \"keyring\" # here\n[mcp]\n"), Some("keyring"));
        assert_eq!(login("cli_auth_credentials_store='file'"), Some("file"));
        assert_eq!(login("cli_auth_credentials_store = \"rm -rf\""), None);
        assert_eq!(login("[profile]\ncli_auth_credentials_store = \"file\""), None);
    }

    #[test]
    fn nothing_but_the_question_reaches_codex() {
        let args = arguments(Path::new("/r"), Some("m"), Some("medium"), &["goals".into()]);
        let text = args.join(" ");
        for part in ["--ephemeral", "--ignore-user-config", "--ignore-rules", "--no-subagents", "--sandbox read-only", "web_search=\"disabled\"", "approval_policy=\"never\"",
            "history.persistence=\"none\"", "analytics.enabled=false", "--disable shell_tool", "--disable hooks", "--disable plugins", "--disable apps",
            "--disable fast_mode", "--cd /r/empty", "--output-schema /r/schema.json"] {
            assert!(text.contains(part), "{part}");
        }
        assert!(!text.contains("--disable goals") && args.last().unwrap() == "-");
        assert_eq!(unknown("Error: Unknown feature flag: memories"), Some("memories".into()));
        assert_eq!(unknown("Error: Unknown feature flag: shell_tool"), None);
        assert_eq!(unknown("error: unexpected argument '--no-subagents' found"), Some("--no-subagents".into()));
    }

    #[test]
    fn an_answer_that_used_a_tool_is_refused() {
        let say = |kind: &str| format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"{kind}\",\"text\":\"hi\"}}}}\n{{\"type\":\"turn.completed\",\"usage\":{{\"input_tokens\":9,\"cached_input_tokens\":4,\"output_tokens\":2}}}}");
        let good = answer(&say("agent_message")).unwrap();
        assert_eq!((good.text.as_str(), good.count), ("hi", Count { read: 9, cached: 4, wrote: 2 }));
        assert_eq!(answer(&say("command_execution")).err().unwrap().kind, "tool");
        assert_eq!(answer("{\"type\":\"turn.failed\",\"error\":{\"message\":\"You've hit your usage limit\"}}").err().unwrap().kind, "limit");
    }
}
