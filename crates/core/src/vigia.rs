//! Vigía: what must hold before a task's commit reaches the base branch and before anything is pushed. It answers
//! with findings, each a line in English for the task's history, and stops the integration when there is one:
//! - secrets and local data in the files the range changes, and personal e-mails in its authors (the secrets
//!   lookout's rules);
//! - signature lines in a commit message (`Co-authored-by`, `Generated with`): the owner is the only signature;
//! - privacy: no tracked path under a linked folder (the project's private notes and local instructions), nor
//!   under `private/`;
//! - licences: only for the packages that are new compared with the base. Cargo, npm and pnpm lockfiles are read;
//!   a licence outside the allowed list, or none at all, stops it;
//! - the owner's vetoes: paths, dependencies and texts the owner never allows in a change.
//!
//! It is also the last step of the review chain: `check_staged` looks at what a change order is about to commit,
//! and a clean look is the `Pass` that a commit, a move of the base branch and a push each require.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::pipeline::git;
use crate::providers;

/// What a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Secret,
    Signature,
    Privacy,
    Licence,
    Veto,
}

/// One thing Vigía will not let through, in a line of English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    pub text: String,
}

impl Finding {
    fn new(rule: Rule, text: impl Into<String>) -> Self {
        Self {
            rule,
            text: text.into(),
        }
    }
}

/// The findings as one note for the task's history and the owner's notice.
pub fn summary(found: &[Finding]) -> String {
    found
        .iter()
        .map(|f| f.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// How long a licence tool may take.
const TOOL_TIMEOUT: Duration = Duration::from_secs(5 * 60);

// ---- Signatures ----------------------------------------------------------------------------------------------

/// The signature lines of a commit message.
pub fn signature_findings(commit: &str, message: &str) -> Vec<Finding> {
    crate::integrate::veto_lines(message)
        .into_iter()
        .map(|l| {
            Finding::new(
                Rule::Signature,
                format!("Commit {commit} has a signature line, and the owner's is the only one allowed: «{l}»"),
            )
        })
        .collect()
}

// ---- Privacy -------------------------------------------------------------------------------------------------

/// The changed paths that sit under a linked folder or under `private/`: they stay local and are never tracked.
pub fn privacy_findings(changed: &[String], links: &[String]) -> Vec<Finding> {
    let mut local: Vec<String> = links
        .iter()
        .map(|l| l.trim().replace('\\', "/").trim_matches('/').to_lowercase())
        .filter(|l| !l.is_empty() && !l.contains(".."))
        .collect();
    local.push("private".into());
    local.sort();
    local.dedup();
    let mut out = Vec::new();
    for path in changed {
        let lower = path.replace('\\', "/").to_lowercase();
        if let Some(under) = local
            .iter()
            .find(|l| lower == **l || lower.starts_with(&format!("{l}/")))
        {
            out.push(Finding::new(
                Rule::Privacy,
                format!("{path} is under {under}, which stays local: it must never be tracked in the repository"),
            ));
        }
    }
    out
}

// ---- The owner's vetoes --------------------------------------------------------------------------------------

/// What a veto looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VetoKind {
    /// A changed path: a folder or file prefix, or a glob.
    Path,
    /// The name of a dependency the change adds to a lockfile.
    Package,
    /// A piece of text in a line the change adds.
    Text,
    /// JSON kind `work`: a kind of work, in the owner's words, that no model may do. Vigía judges a request or an
    /// order against it before work starts; it says nothing about a change, so `veto_findings` skips it.
    Work,
    /// JSON kind `model`: a model ref no role may run on. It is about who works, not about a change, so
    /// `veto_findings` skips it; see [`model_vetoed`]. A head is not offered the model, a model it picks is
    /// replaced, and `runner::run_agent` refuses any call on it.
    Model,
}

/// One thing the owner never allows in a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Veto {
    pub kind: VetoKind,
    pub value: String,
    pub note: String,
}

/// The vetoes of the `vigia.vetoes` setting; an entry that is malformed is left out.
pub fn vetoes(v: &Value) -> Vec<Veto> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let kind = match e["kind"].as_str()? {
                "path" => VetoKind::Path,
                "package" => VetoKind::Package,
                "text" => VetoKind::Text,
                "work" => VetoKind::Work,
                "model" => VetoKind::Model,
                _ => return None,
            };
            let value = e["value"].as_str()?.trim();
            (!value.is_empty()).then(|| Veto {
                kind,
                value: value.to_owned(),
                note: e["note"].as_str().unwrap_or_default().trim().to_owned(),
            })
        })
        .collect()
}

/// The vetoes of work: the kinds of work no model may do.
pub fn work_vetoes(v: &[Veto]) -> Vec<&Veto> {
    v.iter().filter(|x| x.kind == VetoKind::Work).collect()
}

/// A model ref in the form the vetoes compare: the provider and model id of [`providers::run_identity`], lower case.
fn model_identity(model_ref: &str) -> Option<(String, String)> {
    let r = model_ref.trim().to_lowercase();
    if r.is_empty() {
        return None;
    }
    Some(providers::run_identity(&r))
}

/// The Claude family a model id belongs to: the catalog's bare name (`sonnet`) that is the id or one of its
/// hyphen-separated parts (`claude-sonnet-4-5`).
fn claude_family(id: &str) -> Option<&'static str> {
    providers::models_of("claude")
        .map(|m| m.id)
        .find(|family| id.split('-').any(|part| part == *family))
}

/// Whether a model ref is vetoed by a veto of kind `model`. Refs are compared by provider and model id, ignoring
/// case, so `Sonnet` and `claude:sonnet` are one model; a bare Claude name and a full id of its family
/// (`sonnet` and `claude-sonnet-4-5`) match each other, while two different full ids do not.
pub fn model_vetoed(model_ref: &str, v: &[Veto]) -> bool {
    let Some((provider, id)) = model_identity(model_ref) else {
        return false;
    };
    v.iter()
        .filter(|x| x.kind == VetoKind::Model)
        .filter_map(|x| model_identity(&x.value))
        .any(|(p, other)| {
            p == provider
                && (other == id
                    || (provider == "claude"
                        && claude_family(&id).is_some_and(|family| {
                            claude_family(&other) == Some(family)
                                && (id == family || other == family)
                        })))
        })
}

/// The model that takes refused work: the most capable unrestricted one that works with tools and no veto bars.
pub fn first_unrestricted(v: &[Veto]) -> Option<&'static providers::ModelInfo> {
    providers::unrestricted_models(true)
        .into_iter()
        .find(|m| !model_vetoed(m.model_ref, v))
}

/// A path in the form the vetoes compare: lower case, `/` for `\`, no leading `./` or `/`, no trailing `/`.
fn veto_path(path: &str) -> String {
    let p = path.trim().replace('\\', "/").to_lowercase();
    p.trim_start_matches("./").trim_matches('/').to_owned()
}

/// Whether `text` fits `pattern`, where `*` stands for any run of characters.
fn wild(pattern: &[char], text: &[char]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|n| wild(rest, &text[n..])),
        Some((c, rest)) => text
            .split_first()
            .is_some_and(|(t, tail)| t == c && wild(rest, tail)),
    }
}

/// Whether the segments of a path fit the segments of a glob: `**` matches any number of segments (none too), and
/// a `*` inside a segment never crosses a `/`.
fn glob_segments(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|n| glob_segments(rest, &path[n..])),
        Some((seg, rest)) => path.split_first().is_some_and(|(p, tail)| {
            let (s, p): (Vec<char>, Vec<char>) = (seg.chars().collect(), p.chars().collect());
            wild(&s, &p) && glob_segments(rest, tail)
        }),
    }
}

/// Whether a changed path is under a veto's path: a prefix names the folder or file, a glob (any `*`) the path or
/// one of the folders above it.
fn path_vetoed(path: &str, value: &str) -> bool {
    let (path, value) = (veto_path(path), veto_path(value));
    if value.is_empty() {
        return false;
    }
    if !value.contains('*') {
        return path == value || path.starts_with(&format!("{value}/"));
    }
    let pattern: Vec<&str> = value.split('/').collect();
    let segments: Vec<&str> = path.split('/').collect();
    (1..=segments.len()).any(|n| glob_segments(&pattern, &segments[..n]))
}

/// The ways a change breaks the owner's vetoes. `changed` are the paths it touches, `added` its added lines as
/// (path, line) pairs and `new_packages` the names of the dependencies it adds to the lockfiles.
pub fn veto_findings(
    changed: &[String],
    added: &[(String, String)],
    new_packages: &[String],
    vetoes: &[Veto],
) -> Vec<Finding> {
    let mut out = Vec::new();
    for veto in vetoes {
        let because = if veto.note.is_empty() {
            String::new()
        } else {
            format!(": {}", veto.note)
        };
        let value = veto.value.to_lowercase();
        let mut say = |text: String| out.push(Finding::new(Rule::Veto, format!("{text}{because}")));
        match veto.kind {
            VetoKind::Path => {
                for path in changed.iter().filter(|p| path_vetoed(p, &veto.value)) {
                    say(format!("path {path} is vetoed by the owner"));
                }
            }
            VetoKind::Package => {
                let names: BTreeSet<&str> = new_packages
                    .iter()
                    .map(String::as_str)
                    .filter(|n| n.to_lowercase() == value)
                    .collect();
                for name in names {
                    say(format!("package {name} is vetoed by the owner"));
                }
            }
            VetoKind::Text => {
                let files: BTreeSet<&str> = added
                    .iter()
                    .filter(|(_, line)| line.to_lowercase().contains(&value))
                    .map(|(path, _)| path.as_str())
                    .collect();
                for path in files {
                    say(format!(
                        "text «{}» in {path} is vetoed by the owner",
                        veto.value
                    ));
                }
            }
            // Not about a change: work is judged before it starts, models when a role is given one.
            VetoKind::Work | VetoKind::Model => {}
        }
    }
    out
}

/// The lines a change adds, as (path, line): the `+` lines of `git diff -U0`, each with the file it belongs to.
fn added_lines(patch: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut file: Option<String> = None;
    // A `+++` line is a file header only before the first hunk: inside one it is an added line that starts `++`.
    let mut in_hunk = false;
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            (file, in_hunk) = (None, false);
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if let (true, Some(text), Some(path)) = (in_hunk, line.strip_prefix('+'), &file) {
            out.push((path.clone(), text.to_owned()));
        } else if let (false, Some(name)) = (in_hunk, line.strip_prefix("+++ ")) {
            let name = name.split('\t').next().unwrap_or(name).trim_matches('"');
            file = name.strip_prefix("b/").map(str::to_owned);
        }
    }
    out
}

// ---- Licences ------------------------------------------------------------------------------------------------

/// A dependency a change adds, with the licence it declares (None when it declares none or it could not be read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub licence: Option<String>,
}

/// Whether an SPDX expression is covered by the allowed ids: `A OR B` needs one alternative, `A AND B` both, an
/// exception (`WITH`) never narrows the licence it modifies, and the old `A/B` means `A OR B`.
pub fn licence_allowed(expression: &str, allowed: &[String]) -> bool {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    // A dangling operator or an unclosed parenthesis is no valid expression.
    expr(&tokens, &mut at, allowed).is_some_and(|v| v && at == tokens.len())
}

fn expr(t: &[&str], at: &mut usize, allowed: &[String]) -> Option<bool> {
    let mut any = term(t, at, allowed)?;
    while t.get(*at).is_some_and(|w| w.eq_ignore_ascii_case("or")) {
        *at += 1;
        any |= term(t, at, allowed)?;
    }
    Some(any)
}

fn term(t: &[&str], at: &mut usize, allowed: &[String]) -> Option<bool> {
    let mut all = factor(t, at, allowed)?;
    while t.get(*at).is_some_and(|w| w.eq_ignore_ascii_case("and")) {
        *at += 1;
        all &= factor(t, at, allowed)?;
    }
    Some(all)
}

fn factor(t: &[&str], at: &mut usize, allowed: &[String]) -> Option<bool> {
    let word = *t.get(*at)?;
    *at += 1;
    if word == "(" {
        let v = expr(t, at, allowed)?;
        if t.get(*at) != Some(&")") {
            return None;
        }
        *at += 1;
        return Some(v);
    }
    if word == ")" {
        return None;
    }
    if t.get(*at).is_some_and(|w| w.eq_ignore_ascii_case("with")) {
        *at += 2;
    }
    let id = word.trim_end_matches('+');
    Some(allowed.iter().any(|a| a.eq_ignore_ascii_case(id)))
}

/// The new packages whose licence is not allowed, or unknown.
pub fn licence_findings(new: &[Package], allowed: &[String]) -> Vec<Finding> {
    new.iter()
        .filter_map(|p| match p.licence.as_deref().map(str::trim) {
            None | Some("") => Some(Finding::new(
                Rule::Licence,
                format!(
                    "New dependency {} {} declares no licence",
                    p.name, p.version
                ),
            )),
            Some(l) if !licence_allowed(l, allowed) => Some(Finding::new(
                Rule::Licence,
                format!(
                    "New dependency {} {} is under {l}, which is not in the allowed licences",
                    p.name, p.version
                ),
            )),
            Some(_) => None,
        })
        .collect()
}

/// The registry or git packages of a `Cargo.lock`, as (name, version). Workspace members have no source.
fn cargo_packages(lock: &str) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    let (mut name, mut version, mut external) = (String::new(), String::new(), false);
    let mut flush = |name: &mut String, version: &mut String, external: &mut bool| {
        if *external && !name.is_empty() {
            out.insert((std::mem::take(name), std::mem::take(version)));
        }
        name.clear();
        version.clear();
        *external = false;
    };
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            flush(&mut name, &mut version, &mut external);
        } else if let Some(v) = line.strip_prefix("name = ") {
            name = v.trim_matches('"').to_owned();
        } else if let Some(v) = line.strip_prefix("version = ") {
            version = v.trim_matches('"').to_owned();
        } else if line.starts_with("source = ") {
            external = true;
        }
    }
    flush(&mut name, &mut version, &mut external);
    out
}

/// The Cargo packages `tip` adds to `base`.
pub fn new_cargo_packages(base: &str, tip: &str) -> Vec<(String, String)> {
    let before = cargo_packages(base);
    cargo_packages(tip)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect()
}

/// The licences of a `cargo metadata` answer, as (name, version) -> licence.
pub fn cargo_licences(metadata: &Value) -> BTreeMap<(String, String), Option<String>> {
    metadata["packages"]
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|p| {
                    let key = (
                        p["name"].as_str()?.to_owned(),
                        p["version"].as_str()?.to_owned(),
                    );
                    let licence = p["license"]
                        .as_str()
                        .map(str::to_owned)
                        // A package with only a licence file has no expression to check.
                        .filter(|l| !l.trim().is_empty());
                    Some((key, licence))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The npm packages of a `package-lock.json` with their licence, as (name, version) -> licence.
fn npm_packages(lock: &str) -> BTreeMap<(String, String), Option<String>> {
    let Ok(v) = serde_json::from_str::<Value>(lock) else {
        return BTreeMap::new();
    };
    let Some(all) = v["packages"].as_object() else {
        return BTreeMap::new();
    };
    all.iter()
        .filter(|(path, _)| !path.is_empty())
        .filter_map(|(path, p)| {
            let name = path.rsplit("node_modules/").next()?.to_owned();
            let version = p["version"].as_str()?.to_owned();
            let licence = match &p["license"] {
                Value::String(s) => Some(s.clone()),
                Value::Object(o) => o.get("type").and_then(Value::as_str).map(str::to_owned),
                Value::Array(a) => Some(
                    a.iter()
                        .filter_map(|l| l.as_str().or_else(|| l["type"].as_str()))
                        .collect::<Vec<_>>()
                        .join(" OR "),
                ),
                _ => None,
            }
            .filter(|l| !l.trim().is_empty());
            Some(((name, version), licence))
        })
        .collect()
}

/// The npm packages `tip` adds to `base`, with the licence the lockfile gives them.
pub fn new_npm_packages(base: &str, tip: &str) -> Vec<Package> {
    let before = npm_packages(base);
    npm_packages(tip)
        .into_iter()
        .filter(|(k, _)| !before.contains_key(k))
        .map(|((name, version), licence)| Package {
            name,
            version,
            licence,
        })
        .collect()
}

/// The packages of a `pnpm-lock.yaml`, as (name, version): the keys under `packages:` (`/name@1.0.0:` in the old
/// formats, `name@1.0.0:` in the new, with a peer suffix in parentheses at times).
fn pnpm_packages(lock: &str) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    let mut inside = false;
    for line in lock.lines() {
        if !line.starts_with(' ') && !line.trim().is_empty() {
            inside = line.trim_end() == "packages:";
            continue;
        }
        let Some(key) = line
            .strip_prefix("  ")
            .filter(|k| inside && !k.starts_with(' ') && k.trim_end().ends_with(':'))
        else {
            continue;
        };
        let key = key
            .trim_end()
            .trim_end_matches(':')
            .trim_matches(['\'', '"'])
            .trim_start_matches('/');
        let key = key.split('(').next().unwrap_or(key);
        if let Some(i) = key.rfind('@').filter(|i| *i > 0) {
            out.insert((key[..i].to_owned(), key[i + 1..].to_owned()));
        }
    }
    out
}

/// The pnpm packages `tip` adds to `base`, as (name, version).
pub fn new_pnpm_packages(base: &str, tip: &str) -> Vec<(String, String)> {
    let before = pnpm_packages(base);
    pnpm_packages(tip)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect()
}

/// The licences in `pnpm licenses list --json`: a map from licence to the packages under it.
pub fn pnpm_licences(listing: &Value) -> BTreeMap<(String, String), Option<String>> {
    let mut out = BTreeMap::new();
    if let Some(all) = listing.as_object() {
        for (licence, packages) in all {
            for p in packages.as_array().into_iter().flatten() {
                let Some(name) = p["name"].as_str() else {
                    continue;
                };
                for v in p["versions"].as_array().into_iter().flatten() {
                    if let Some(v) = v.as_str() {
                        out.insert(
                            (name.to_owned(), v.to_owned()),
                            Some(licence.clone()).filter(|l| !l.eq_ignore_ascii_case("unknown")),
                        );
                    }
                }
            }
        }
    }
    out
}

/// Pair new packages with the licences a tool gave; a package the tool did not list has no licence.
pub fn with_licences(
    new: Vec<(String, String)>,
    known: &BTreeMap<(String, String), Option<String>>,
) -> Vec<Package> {
    new.into_iter()
        .map(|(name, version)| {
            let licence = known
                .get(&(name.clone(), version.clone()))
                .cloned()
                .flatten();
            Package {
                name,
                version,
                licence,
            }
        })
        .collect()
}

// ---- Git and tools -------------------------------------------------------------------------------------------

/// A git command that gives raw bytes, with no console window. Blocking: call it off the async threads.
fn git_bytes(repo: &Path, args: &[String]) -> Result<Vec<u8>, String> {
    let mut cmd = std::process::Command::new("git");
    cmd.arg("-C").arg(repo).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.first().map_or("", String::as_str),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// A file as it is in a revision; empty when it is not there.
async fn show(repo: &Path, rev: &str, path: &str) -> String {
    let (repo, spec) = (repo.to_path_buf(), format!("{rev}:{path}"));
    tokio::task::spawn_blocking(move || git_bytes(&repo, &["show".into(), spec]))
        .await
        .ok()
        .and_then(Result::ok)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// Run a tool in `dir` with no console window and return what it printed.
async fn tool_output(dir: &Path, program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let Some(exe) = crate::checks::resolve(dir, program) else {
        return Err(format!("{program} was not found"));
    };
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(TOOL_TIMEOUT, cmd.output())
        .await
        .map_err(|_| format!("{program} took too long"))?
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "{program} {} failed: {}",
            args.first().unwrap_or(&""),
            why.lines().last().unwrap_or("no message").trim()
        ));
    }
    Ok(out.stdout)
}

/// The two texts of a lockfile a change compares: the one before and the one after.
struct LockChange<'a> {
    /// The path in `repo`, which says the tool and where to run it.
    path: &'a str,
    /// The path as the findings show it (a linked repository's has its prefix).
    label: &'a str,
    before: &'a str,
    after: &'a str,
}

/// The licences of what a lockfile change adds, or the finding that says they could not be read.
async fn licences_of_change(
    repo: &Path,
    lock: &LockChange<'_>,
    allowed: &[String],
) -> Vec<Finding> {
    let LockChange {
        path,
        label,
        before,
        after,
    } = lock;
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let at: PathBuf = repo.join(dir);
    let unread = |why: String| {
        vec![Finding::new(
            Rule::Licence,
            format!("The licences of the new dependencies in {label} could not be read: {why}"),
        )]
    };
    match file {
        "Cargo.lock" => {
            let new = new_cargo_packages(before, after);
            if new.is_empty() {
                return Vec::new();
            }
            let listed = tool_output(
                &at,
                "cargo",
                &["metadata", "--format-version", "1", "--locked", "--offline"],
            )
            .await
            .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
            match listed {
                Ok(meta) => licence_findings(&with_licences(new, &cargo_licences(&meta)), allowed),
                Err(why) => unread(why),
            }
        }
        "package-lock.json" => licence_findings(&new_npm_packages(before, after), allowed),
        "pnpm-lock.yaml" => {
            let new = new_pnpm_packages(before, after);
            if new.is_empty() {
                return Vec::new();
            }
            let listed = tool_output(&at, "pnpm", &["licenses", "list", "--json"])
                .await
                .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
            match listed {
                Ok(listing) => {
                    licence_findings(&with_licences(new, &pnpm_licences(&listing)), allowed)
                }
                Err(why) => unread(why),
            }
        }
        _ => Vec::new(),
    }
}

/// The licences of what the revision `tip` adds to the lockfiles among `locks` compared with `base`. An empty `tip`
/// is the index. `prefix` goes before the paths the findings show.
async fn licences_of_range(
    repo: &Path,
    (base, tip): (&str, &str),
    prefix: &str,
    locks: &[String],
    allowed: &[String],
) -> Vec<Finding> {
    let mut out = Vec::new();
    for path in locks {
        let (before, after) = (show(repo, base, path).await, show(repo, tip, path).await);
        let lock = LockChange {
            path,
            label: &format!("{prefix}{path}"),
            before: &before,
            after: &after,
        };
        out.extend(licences_of_change(repo, &lock, allowed).await);
    }
    out
}

/// The changed paths that are dependency lockfiles.
fn lockfiles(changed: &[String]) -> Vec<String> {
    changed
        .iter()
        .filter(|p| {
            let file = p.rsplit('/').next().unwrap_or(p);
            ["Cargo.lock", "package-lock.json", "pnpm-lock.yaml"].contains(&file)
        })
        .cloned()
        .collect()
}

/// The names of the dependencies a lockfile change adds, read with no external tool.
fn new_names(path: &str, before: &str, after: &str) -> Vec<String> {
    match path.rsplit('/').next().unwrap_or(path) {
        "Cargo.lock" => new_cargo_packages(before, after)
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
        "package-lock.json" => new_npm_packages(before, after)
            .into_iter()
            .map(|p| p.name)
            .collect(),
        "pnpm-lock.yaml" => new_pnpm_packages(before, after)
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
        _ => Vec::new(),
    }
}

/// The names of the dependencies `tip` adds to the lockfiles among `locks`, read from Git.
async fn new_package_names(repo: &Path, base: &str, tip: &str, locks: &[String]) -> Vec<String> {
    let mut names = BTreeSet::new();
    for path in locks {
        let (before, after) = (show(repo, base, path).await, show(repo, tip, path).await);
        names.extend(new_names(path, &before, &after));
    }
    names.into_iter().collect()
}

fn secret_line(f: &murmuria_lookout::Finding) -> String {
    format!(
        "Possible secret or local data in {}{}: {} ({})",
        f.path,
        if f.line > 0 {
            format!(":{}", f.line)
        } else {
            String::new()
        },
        f.rule.label(murmuria_lookout::Lang::En),
        f.masked
    )
}

/// Everything Vigía checks on the commits `base..tip` of `repo`. `links` are the project's linked folders;
/// `allowed` the licences a new dependency may have; `licences` is off when the checked-out files are not `tip`'s
/// (a push of the base branch). `vetoes` are the owner's, checked every time. An Err is a git failure that left the
/// range unchecked, which also stops the task.
pub async fn check(
    repo: &Path,
    base: &str,
    tip: &str,
    links: &[String],
    allowed: &[String],
    licences: bool,
    vetoes: &[Veto],
) -> Result<Vec<Finding>, String> {
    let range = format!("{base}..{tip}");
    let changed: Vec<String> = git(
        repo,
        &["diff", "--name-only", "--diff-filter=ACMR", "-z", base, tip],
    )
    .await?
    .split('\0')
    .filter(|p| !p.is_empty())
    .map(str::to_owned)
    .collect();
    let mut found = privacy_findings(&changed, links);

    // The messages of the commits: `%h`, a tab, the whole message, then a NUL.
    let log = git(repo, &["log", "--format=%h%x09%B%x00", &range]).await?;
    for entry in log.split('\0').map(str::trim).filter(|e| !e.is_empty()) {
        let (hash, message) = entry.split_once('\t').unwrap_or((entry, ""));
        found.extend(signature_findings(hash, message));
    }

    // The files as Git stores them, and the authors: the lookout reads files and runs git, off the API's threads.
    let (r, t, files, rng) = (repo.to_path_buf(), tip.to_owned(), changed.clone(), range);
    let leaks = tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        for path in &files {
            let bytes = git_bytes(&r, &["show".into(), format!("{t}:{path}")])?;
            lines.extend(
                murmuria_lookout::scan_blob(path, &bytes)
                    .iter()
                    .map(secret_line),
            );
        }
        let authors = murmuria_lookout::scan_authors(&r, &[rng]).map_err(|e| e.to_string())?;
        lines.extend(authors.iter().map(secret_line));
        Ok(lines)
    })
    .await
    .map_err(|e| e.to_string())??;
    found.extend(leaks.into_iter().map(|l| Finding::new(Rule::Secret, l)));

    let locks = lockfiles(&changed);
    if licences {
        found.extend(licences_of_range(repo, (base, tip), "", &locks, allowed).await);
    }

    let added = added_in(repo, vetoes, &[base, tip]).await?;
    let packages = new_packages_in(repo, vetoes, (base, tip), &locks).await;
    found.extend(veto_findings(&changed, &added, &packages, vetoes));
    Ok(found)
}

/// The lines a change adds, when a text veto needs them: `rev` are the arguments of `git diff` that pick the change.
async fn added_in(
    repo: &Path,
    vetoes: &[Veto],
    rev: &[&str],
) -> Result<Vec<(String, String)>, String> {
    if !vetoes.iter().any(|v| v.kind == VetoKind::Text) {
        return Ok(Vec::new());
    }
    let mut args = vec!["-c", "core.quotepath=false", "diff", "-U0", "--no-color"];
    args.extend_from_slice(rev);
    Ok(added_lines(&git(repo, &args).await?))
}

/// The names of the new dependencies in `locks`, when a package veto needs them.
async fn new_packages_in(
    repo: &Path,
    vetoes: &[Veto],
    (base, tip): (&str, &str),
    locks: &[String],
) -> Vec<String> {
    if vetoes.iter().any(|v| v.kind == VetoKind::Package) {
        new_package_names(repo, base, tip, locks).await
    } else {
        Vec::new()
    }
}

/// Proof that Vigía has had its say on a change: the only way to get one is [`pass_if_clean`] or [`not_required`],
/// so a commit that asks for a `Pass` cannot skip the check by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    skipped: bool,
}

impl Pass {
    /// Whether Vigía did not run because the project needs none (not exposed, and the security department is off).
    pub fn skipped(&self) -> bool {
        self.skipped
    }
}

/// The pass of a change Vigía found nothing wrong with, or the findings that stop it.
pub fn pass_if_clean(found: &[Finding]) -> Result<Pass, Vec<Finding>> {
    if found.is_empty() {
        Ok(Pass { skipped: false })
    } else {
        Err(found.to_vec())
    }
}

/// The pass of a project that needs no Vigía: only when it is not exposed and the security department is off. None
/// means Vigía must run.
pub fn not_required(exposed: bool, security_on: bool) -> Option<Pass> {
    (!exposed && !security_on).then_some(Pass { skipped: true })
}

/// Everything Vigía checks on what `repo` is about to commit (its staged change), and the same on each of `extra`,
/// the linked repositories as (prefix such as `shared/`, path), whose paths show with their prefix. `links`,
/// `allowed` and `vetoes` are as in [`check`]. An Err is a git failure that left the change unchecked.
pub async fn check_staged(
    repo: &Path,
    extra: &[(String, PathBuf)],
    links: &[String],
    allowed: &[String],
    vetoes: &[Veto],
) -> Result<Vec<Finding>, String> {
    let mut found = check_staged_repo(repo, "", links, allowed, vetoes).await?;
    for (prefix, at) in extra {
        // A linked repository has no linked folders of its own: only its `private/` stays local.
        found.extend(check_staged_repo(at, prefix, &[], allowed, vetoes).await?);
    }
    Ok(found)
}

/// [`check_staged`] for one repository, with `prefix` before every path it shows or compares with the vetoes.
async fn check_staged_repo(
    repo: &Path,
    prefix: &str,
    links: &[String],
    allowed: &[String],
    vetoes: &[Veto],
) -> Result<Vec<Finding>, String> {
    let changed: Vec<String> = git(
        repo,
        &[
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACMR",
            "-z",
        ],
    )
    .await?
    .split('\0')
    .filter(|p| !p.is_empty())
    .map(str::to_owned)
    .collect();
    let shown: Vec<String> = changed.iter().map(|p| format!("{prefix}{p}")).collect();
    // Judged by the paths inside the repository: a linked repository called `private` keeps its own files.
    let mut found = privacy_findings(&changed, links);
    for finding in &mut found {
        finding.text.insert_str(0, prefix);
    }

    let (at, tag) = (repo.to_path_buf(), prefix.to_owned());
    let leaks = tokio::task::spawn_blocking(move || {
        murmuria_lookout::scan_staged(&at).map(|all| {
            all.into_iter()
                .map(|mut f| {
                    f.path = format!("{tag}{}", f.path);
                    secret_line(&f)
                })
                .collect::<Vec<_>>()
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    found.extend(leaks.into_iter().map(|l| Finding::new(Rule::Secret, l)));

    let locks = lockfiles(&changed);
    found.extend(licences_of_range(repo, ("HEAD", ""), prefix, &locks, allowed).await);

    let added: Vec<(String, String)> = added_in(repo, vetoes, &["--cached"])
        .await?
        .into_iter()
        .map(|(path, line)| (format!("{prefix}{path}"), line))
        .collect();
    let packages = new_packages_in(repo, vetoes, ("HEAD", ""), &locks).await;
    found.extend(veto_findings(&shown, &added, &packages, vetoes));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn allowed() -> Vec<String> {
        crate::settings::PERMISSIVE_LICENCES
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    }

    #[test]
    fn a_co_author_or_generated_with_line_is_a_signature_finding() {
        let msg = "Add the thing\n\nBody.\n\nCo-Authored-By: Someone <someone@example.com>\n🤖 Generated with a tool";
        let found = signature_findings("abc1234", msg);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|f| f.rule == Rule::Signature));
        assert!(found[0].text.contains("abc1234") && found[0].text.contains("Co-Authored-By"));
        assert!(signature_findings("abc1234", "Fix the co-authored-by parser\n").is_empty());
        assert!(signature_findings("abc1234", "Add a thing").is_empty());
    }

    #[test]
    fn a_tracked_private_or_linked_path_is_a_privacy_finding() {
        let links = vec![
            "notes".to_owned(),
            "CLAUDE.md".to_owned(),
            "/local\\".to_owned(),
        ];
        let changed: Vec<String> = [
            "src/main.rs",
            "private/docs/a.md",
            "Private/x",
            "notes/today.md",
            "notes2/ok.md",
            "CLAUDE.md",
            "local/a/b",
            "src/private/ok.rs",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let found = privacy_findings(&changed, &links);
        let paths: Vec<&str> = found
            .iter()
            .map(|f| f.text.split(' ').next().unwrap())
            .collect();
        assert_eq!(
            paths,
            [
                "private/docs/a.md",
                "Private/x",
                "notes/today.md",
                "CLAUDE.md",
                "local/a/b"
            ]
        );
        assert!(found.iter().all(|f| f.rule == Rule::Privacy));
    }

    #[test]
    fn licence_expressions_are_judged_by_spdx_rules() {
        let a = allowed();
        for ok in [
            "MIT",
            "mit",
            "MIT OR Apache-2.0",
            "MIT/Apache-2.0",
            "(MIT OR GPL-3.0-only) AND Zlib",
            "Apache-2.0 WITH LLVM-exception",
            "GPL-3.0-only OR MIT",
            "Apache-2.0+",
        ] {
            assert!(licence_allowed(ok, &a), "{ok}");
        }
        for bad in [
            "GPL-3.0-only",
            "GPL-3.0-only AND MIT",
            "MIT AND GPL-3.0-or-later",
            "(GPL-2.0-only OR LGPL-3.0)",
            "",
            "SEE LICENSE IN LICENSE.txt",
            "MIT OR",
        ] {
            assert!(!licence_allowed(bad, &a), "{bad}");
        }
    }

    #[test]
    fn a_new_package_under_gpl_or_with_no_licence_is_a_finding() {
        let new = vec![
            Package {
                name: "good".into(),
                version: "1.0.0".into(),
                licence: Some("MIT".into()),
            },
            Package {
                name: "viral".into(),
                version: "2.1.0".into(),
                licence: Some("GPL-3.0".into()),
            },
            Package {
                name: "mystery".into(),
                version: "0.3.0".into(),
                licence: None,
            },
            Package {
                name: "blank".into(),
                version: "0.1.0".into(),
                licence: Some("  ".into()),
            },
        ];
        let found = licence_findings(&new, &allowed());
        assert_eq!(found.len(), 3);
        assert!(found[0].text.contains("viral 2.1.0 is under GPL-3.0"));
        assert!(found[1].text.contains("mystery 0.3.0 declares no licence"));
        assert!(found[2].text.contains("blank 0.1.0 declares no licence"));
        assert!(found.iter().all(|f| f.rule == Rule::Licence));
        assert!(licence_findings(&new[..1], &allowed()).is_empty());
        // The owner's own list wins over the default one.
        assert!(licence_findings(&new[1..2], &["GPL-3.0".to_owned()]).is_empty());
    }

    #[test]
    fn only_packages_new_compared_with_the_base_are_judged() {
        let base = "[[package]]\nname = \"murmuria-core\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
        let tip = format!(
            "{base}\n[[package]]\nname = \"serde\"\nversion = \"1.0.2\"\nsource = \"registry+x\"\n\n[[package]]\nname = \"new-crate\"\nversion = \"0.4.0\"\nsource = \"registry+x\"\n\n[[package]]\nname = \"murmuria-extra\"\nversion = \"0.1.0\"\n"
        );
        assert_eq!(
            new_cargo_packages(base, &tip),
            vec![
                ("new-crate".to_owned(), "0.4.0".to_owned()),
                ("serde".to_owned(), "1.0.2".to_owned())
            ]
        );
        assert!(new_cargo_packages(&tip, &tip).is_empty());

        let meta = json!({"packages": [
            {"name": "new-crate", "version": "0.4.0", "license": "GPL-3.0"},
            {"name": "serde", "version": "1.0.2", "license": "MIT OR Apache-2.0"},
            {"name": "nolicence", "version": "1.0.0", "license": null, "license_file": "LICENSE"}
        ]});
        let known = cargo_licences(&meta);
        let pkgs = with_licences(new_cargo_packages(base, &tip), &known);
        let found = licence_findings(&pkgs, &allowed());
        assert_eq!(found.len(), 1);
        assert!(found[0].text.contains("new-crate 0.4.0 is under GPL-3.0"));
    }

    #[test]
    fn new_npm_packages_come_with_the_licence_of_the_lockfile() {
        let lock = |extra: &str| {
            format!(
                r#"{{"lockfileVersion": 3, "packages": {{
                  "": {{"name": "panel"}},
                  "node_modules/react": {{"version": "19.0.0", "license": "MIT"}}{extra}
                }}}}"#
            )
        };
        let base = lock("");
        let tip = lock(
            r#", "node_modules/copyleft": {"version": "1.2.0", "license": "AGPL-3.0"},
                "node_modules/a/node_modules/@s/nolic": {"version": "0.0.1"},
                "node_modules/old-style": {"version": "1.0.0", "license": {"type": "ISC"}}"#,
        );
        let new = new_npm_packages(&base, &tip);
        let names: Vec<_> = new
            .iter()
            .map(|p| (p.name.as_str(), p.licence.as_deref()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("@s/nolic", None),
                ("copyleft", Some("AGPL-3.0")),
                ("old-style", Some("ISC"))
            ]
        );
        assert_eq!(licence_findings(&new, &allowed()).len(), 2);
        assert!(new_npm_packages(&tip, &tip).is_empty());
        assert!(new_npm_packages("not json", "also not").is_empty());
    }

    #[test]
    fn new_pnpm_packages_are_read_from_both_lockfile_formats() {
        let base = "lockfileVersion: '9.0'\n\nimporters:\n  .:\n    dependencies:\n      a:\n        version: 1.0.0\n\npackages:\n\n  a@1.0.0:\n    resolution: {integrity: x}\n\nsnapshots:\n\n  a@1.0.0: {}\n";
        let tip = format!(
            "{base}\npackages:\n\n  '@scope/b@2.0.0':\n    resolution: {{integrity: y}}\n\n  c@3.1.0(react@19.0.0):\n    resolution: {{integrity: z}}\n"
        );
        // The base's `packages:` has `a`, the tip adds two (the duplicated section header is read the same).
        assert_eq!(
            new_pnpm_packages(base, &tip),
            vec![
                ("@scope/b".to_owned(), "2.0.0".to_owned()),
                ("c".to_owned(), "3.1.0".to_owned())
            ]
        );
        let old = "packages:\n\n  /d@4.0.0:\n    resolution: {}\n  /@e/f@5.0.0(x@1.0.0):\n    resolution: {}\n";
        assert_eq!(
            new_pnpm_packages("", old),
            vec![
                ("@e/f".to_owned(), "5.0.0".to_owned()),
                ("d".to_owned(), "4.0.0".to_owned())
            ]
        );
        let listing = json!({
            "MIT": [{"name": "d", "versions": ["4.0.0"]}],
            "GPL-3.0": [{"name": "@e/f", "versions": ["5.0.0"]}]
        });
        let pkgs = with_licences(new_pnpm_packages("", old), &pnpm_licences(&listing));
        let found = licence_findings(&pkgs, &allowed());
        assert_eq!(found.len(), 1);
        assert!(found[0].text.contains("@e/f 5.0.0 is under GPL-3.0"));
        // A package the listing does not know has no licence.
        let unknown = with_licences(
            vec![("zz".into(), "1.0.0".into())],
            &pnpm_licences(&listing),
        );
        assert_eq!(licence_findings(&unknown, &allowed()).len(), 1);
    }

    fn veto(kind: VetoKind, value: &str, note: &str) -> Veto {
        Veto {
            kind,
            value: value.to_owned(),
            note: note.to_owned(),
        }
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn work_and_model_vetoes_are_read_and_a_malformed_one_is_left_out() {
        let read = vetoes(&json!([
            {"kind": "work", "value": " scraping sites that forbid it ", "note": "terms of use"},
            {"kind": "model", "value": "ollama:qwen3.8:27b"},
            {"kind": "work", "value": ""},
            {"kind": "model"},
            {"kind": "model", "value": 3},
            {"kind": "work", "value": "no note", "note": 3}
        ]));
        assert_eq!(
            read,
            vec![
                veto(
                    VetoKind::Work,
                    "scraping sites that forbid it",
                    "terms of use"
                ),
                veto(VetoKind::Model, "ollama:qwen3.8:27b", ""),
                veto(VetoKind::Work, "no note", ""),
            ]
        );
        let work: Vec<&str> = work_vetoes(&read)
            .iter()
            .map(|v| v.value.as_str())
            .collect();
        assert_eq!(work, ["scraping sites that forbid it", "no note"]);
        assert!(work_vetoes(&[veto(VetoKind::Path, "src", "")]).is_empty());
    }

    #[test]
    fn veto_findings_ignores_work_and_model_vetoes() {
        let changed = strings(&["src/main.rs", "ollama:qwen3.8:27b"]);
        let added = vec![(
            "src/main.rs".to_owned(),
            "scraping sites that forbid it".to_owned(),
        )];
        let found = veto_findings(
            &changed,
            &added,
            &strings(&["sonnet"]),
            &[
                veto(VetoKind::Work, "scraping sites that forbid it", ""),
                veto(VetoKind::Work, "src", ""),
                veto(VetoKind::Model, "sonnet", ""),
                veto(VetoKind::Model, "ollama:qwen3.8:27b", ""),
            ],
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_vetoed_model_matches_by_provider_and_id_ignoring_case() {
        let only = |value: &str| [veto(VetoKind::Model, value, "")];
        // A bare Claude name, its provider form, case variants and the full id of its family are one model.
        for (vetoed, asked) in [
            ("sonnet", "sonnet"),
            ("sonnet", "SONNET"),
            ("Sonnet", "claude:sonnet"),
            ("sonnet", "claude-sonnet-4-5"),
            ("claude-sonnet-4-5", "sonnet"),
            ("Claude-Sonnet-4-5", "CLAUDE-SONNET-4-5"),
            (
                "ollama:huihui_ai/qwen3.8-abliterated:27b",
                "OLLAMA:Huihui_AI/Qwen3.8-Abliterated:27b",
            ),
            ("openai:gpt-5", "openai:GPT-5"),
        ] {
            assert!(
                model_vetoed(asked, &only(vetoed)),
                "{asked} against {vetoed}"
            );
        }
        for (vetoed, asked) in [
            ("sonnet", "opus"),
            ("sonnet", "claude-opus-4-1"),
            ("claude-sonnet-4-5", "claude-sonnet-5-5"),
            ("sonnet", "ollama:sonnet"),
            ("openai:gpt-5", "openai:gpt-5-mini"),
            ("openai:gpt-5", "openrouter:openai/gpt-5"),
            ("sonnet", ""),
            ("", "sonnet"),
        ] {
            assert!(
                !model_vetoed(asked, &only(vetoed)),
                "{asked} against {vetoed}"
            );
        }
        // Only vetoes of kind `model` count, and with none nothing is vetoed.
        assert!(!model_vetoed(
            "sonnet",
            &[veto(VetoKind::Work, "sonnet", "")]
        ));
        assert!(!model_vetoed("sonnet", &[]));
    }

    #[test]
    fn vetoes_are_read_from_the_setting_and_malformed_ones_are_left_out() {
        let read = vetoes(&json!([
            {"kind": "path", "value": " secrets/ ", "note": "keys live elsewhere"},
            {"kind": "package", "value": "left-pad"},
            {"kind": "text", "value": "internal.example", "note": 3},
            {"kind": "text", "value": ""},
            {"kind": "licence", "value": "GPL"},
            {"value": "x"},
            "oops"
        ]));
        assert_eq!(
            read,
            vec![
                veto(VetoKind::Path, "secrets/", "keys live elsewhere"),
                veto(VetoKind::Package, "left-pad", ""),
                veto(VetoKind::Text, "internal.example", ""),
            ]
        );
        assert!(vetoes(&json!({"kind": "path"})).is_empty());
        assert!(vetoes(&json!(null)).is_empty());
    }

    #[test]
    fn a_path_veto_by_prefix_or_glob_is_one_finding() {
        let changed = strings(&[
            "src/main.rs",
            "Secrets\\prod\\key.pem",
            "docs/a/b/notes.md",
            "docs/readme.md",
            "ui/app.min.js",
            "ui/deep/app.min.js",
            "secretsauce.txt",
        ]);
        let one = |value: &str| -> Vec<String> {
            veto_findings(&changed, &[], &[], &[veto(VetoKind::Path, value, "never")])
                .into_iter()
                .map(|f| f.text)
                .collect()
        };
        // A folder, as a prefix: case and separators do not matter, and `secretsauce.txt` is not under it.
        assert_eq!(
            one("secrets"),
            ["path Secrets\\prod\\key.pem is vetoed by the owner: never"]
        );
        assert_eq!(one("./SECRETS/prod/"), one("secrets"));
        // A file, as a prefix of itself.
        assert_eq!(
            one("docs/readme.md"),
            ["path docs/readme.md is vetoed by the owner: never"]
        );
        // `*` stays inside one segment, `**` crosses them.
        assert_eq!(one("ui/*.min.js").len(), 1);
        assert_eq!(one("ui/**/*.min.js").len(), 2);
        assert_eq!(one("**/*.min.js").len(), 2);
        assert_eq!(one("docs/*/notes.md").len(), 0);
        assert_eq!(one("docs/**/notes.md").len(), 1);
        // A glob that names a folder vetoes what is under it.
        assert_eq!(one("docs/*").len(), 2);
        assert!(one("elsewhere/**").is_empty());
        let found = veto_findings(&changed, &[], &[], &[veto(VetoKind::Path, "src", "")]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule, Rule::Veto);
        assert_eq!(found[0].text, "path src/main.rs is vetoed by the owner");
    }

    #[test]
    fn a_package_veto_is_an_exact_name_in_any_case() {
        let packages = strings(&["Left-Pad", "left-pad-extra", "@scope/left-pad"]);
        let found = veto_findings(
            &[],
            &[],
            &packages,
            &[veto(VetoKind::Package, "LEFT-PAD", "abandoned")],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule, Rule::Veto);
        assert_eq!(
            found[0].text,
            "package Left-Pad is vetoed by the owner: abandoned"
        );
    }

    #[test]
    fn a_text_veto_is_a_substring_of_an_added_line_in_any_case() {
        let added = vec![
            ("src/a.rs".to_owned(), "let x = 1;".to_owned()),
            (
                "src/b.rs".to_owned(),
                "// see https://Internal.Example/x".to_owned(),
            ),
            (
                "src/b.rs".to_owned(),
                "let y = \"internal.example\";".to_owned(),
            ),
        ];
        let found = veto_findings(
            &[],
            &added,
            &[],
            &[veto(VetoKind::Text, "internal.example", "private host")],
        );
        // Two lines in one file are one finding.
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule, Rule::Veto);
        assert_eq!(
            found[0].text,
            "text «internal.example» in src/b.rs is vetoed by the owner: private host"
        );
    }

    #[test]
    fn unrelated_changes_break_no_veto() {
        let all = [
            veto(VetoKind::Path, "secrets/**", ""),
            veto(VetoKind::Package, "left-pad", ""),
            veto(VetoKind::Text, "internal.example", ""),
        ];
        let changed = strings(&["src/main.rs", "Cargo.lock"]);
        let added = vec![("src/main.rs".to_owned(), "fn main() {}".to_owned())];
        assert!(veto_findings(&changed, &added, &strings(&["serde"]), &all).is_empty());
        assert!(veto_findings(&changed, &added, &[], &[]).is_empty());
    }

    #[test]
    fn the_added_lines_of_a_patch_are_paired_with_their_file() {
        let patch = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,0 +2,2 @@\n+one\n+++ two\n@@ -5 +6 @@\n-old\n+new\ndiff --git a/gone.txt b/gone.txt\ndeleted file mode 100644\n--- a/gone.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-bye\ndiff --git a/dir/my file.txt b/dir/my file.txt\n--- a/dir/my file.txt\n+++ b/dir/my file.txt\t\n@@ -0,0 +1 @@\n+spaced\n";
        let pairs = |p: &[(&str, &str)]| -> Vec<(String, String)> {
            p.iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect()
        };
        assert_eq!(
            added_lines(patch),
            pairs(&[
                ("a.txt", "one"),
                ("a.txt", "++ two"),
                ("a.txt", "new"),
                ("dir/my file.txt", "spaced")
            ])
        );
    }

    fn sh(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@users.noreply.github.com",
            ])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn temp_repo(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("murmuria-vigia-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        sh(&d, &["init", "-q", "-b", "main"]);
        d
    }

    #[tokio::test]
    async fn check_reports_the_vetoes_a_commit_breaks() {
        let dir = temp_repo("vetoes");
        std::fs::write(dir.join("a.txt"), "start\n").unwrap();
        sh(&dir, &["add", "-A"]);
        sh(&dir, &["commit", "-q", "-m", "first"]);
        std::fs::create_dir_all(dir.join("vault")).unwrap();
        std::fs::write(dir.join("vault/data.txt"), "nothing\n").unwrap();
        std::fs::write(dir.join("a.txt"), "start\ncall Internal.Example now\n").unwrap();
        std::fs::write(
            dir.join("Cargo.lock"),
            "[[package]]\nname = \"left-pad\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\n",
        )
        .unwrap();
        sh(&dir, &["add", "-A"]);
        sh(&dir, &["commit", "-q", "-m", "second"]);
        let owner = [
            veto(VetoKind::Path, "vault/", "kept local"),
            veto(VetoKind::Text, "internal.example", "private host"),
            veto(VetoKind::Package, "left-pad", ""),
            veto(VetoKind::Path, "elsewhere", ""),
        ];
        let found = check(&dir, "HEAD~1", "HEAD", &[], &allowed(), false, &owner)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let vetoed: Vec<&str> = found
            .iter()
            .filter(|f| f.rule == Rule::Veto)
            .map(|f| f.text.as_str())
            .collect();
        assert_eq!(
            vetoed,
            [
                "path vault/data.txt is vetoed by the owner: kept local",
                "text «internal.example» in a.txt is vetoed by the owner: private host",
                "package left-pad is vetoed by the owner",
            ]
        );
        assert_eq!(found.len(), 3, "{found:?}");
    }

    #[tokio::test]
    async fn check_with_no_vetoes_finds_nothing_in_a_clean_commit() {
        let dir = temp_repo("clean");
        std::fs::write(dir.join("a.txt"), "start\n").unwrap();
        sh(&dir, &["add", "-A"]);
        sh(&dir, &["commit", "-q", "-m", "first"]);
        std::fs::write(dir.join("a.txt"), "start\nmore\n").unwrap();
        sh(&dir, &["add", "-A"]);
        sh(&dir, &["commit", "-q", "-m", "second"]);
        let found = check(&dir, "HEAD~1", "HEAD", &[], &allowed(), false, &[])
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(found.is_empty(), "{found:?}");
    }

    /// A repository with one commit and the given files staged on top of it.
    fn staged_repo(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = temp_repo(tag);
        std::fs::write(dir.join("base.txt"), "start\n").unwrap();
        sh(&dir, &["add", "-A"]);
        sh(&dir, &["commit", "-q", "-m", "first"]);
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        sh(&dir, &["add", "-A"]);
        dir
    }

    /// What `check_staged` says about a repository with these staged files, and the repository is removed.
    async fn staged_findings(tag: &str, files: &[(&str, &str)], vetoes: &[Veto]) -> Vec<Finding> {
        let dir = staged_repo(tag, files);
        let found = check_staged(&dir, &[], &[], &allowed(), vetoes).await;
        let _ = std::fs::remove_dir_all(&dir);
        found.unwrap()
    }

    #[tokio::test]
    async fn a_staged_token_is_a_secret_finding() {
        let token = format!("{}{}", "ghp_", "c".repeat(36));
        let found = staged_findings("staged-secret", &[("src/conf.txt", &token)], &[]).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::Secret);
        assert!(found[0].text.contains("src/conf.txt"), "{}", found[0].text);
    }

    #[tokio::test]
    async fn a_staged_gpl_package_is_a_licence_finding() {
        let lock = r#"{"lockfileVersion": 3, "packages": {
            "": {"name": "panel"},
            "node_modules/viral": {"version": "2.1.0", "license": "GPL-3.0"},
            "node_modules/fine": {"version": "1.0.0", "license": "MIT"}}}"#;
        let found = staged_findings("staged-licence", &[("package-lock.json", lock)], &[]).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::Licence);
        assert!(found[0].text.contains("viral 2.1.0 is under GPL-3.0"));
    }

    #[tokio::test]
    async fn a_staged_vetoed_path_is_a_veto_finding() {
        let owner = [veto(VetoKind::Path, "vault/", "kept local")];
        let files = [("vault/data.txt", "nothing\n"), ("src/ok.txt", "fine\n")];
        let found = staged_findings("staged-veto", &files, &owner).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::Veto);
        assert_eq!(
            found[0].text,
            "path vault/data.txt is vetoed by the owner: kept local"
        );
    }

    #[tokio::test]
    async fn staged_vetoed_text_and_packages_are_read_from_the_index() {
        let owner = [
            veto(VetoKind::Text, "internal.example", ""),
            veto(VetoKind::Package, "left-pad", ""),
        ];
        let lock =
            "[[package]]\nname = \"left-pad\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\n";
        let files = [
            ("base.txt", "start\ncall internal.example\n"),
            ("Cargo.lock", lock),
        ];
        let found = staged_findings("staged-veto-text", &files, &owner).await;
        let texts: Vec<&str> = found.iter().map(|f| f.text.as_str()).collect();
        assert!(
            texts.contains(&"text «internal.example» in base.txt is vetoed by the owner"),
            "{texts:?}"
        );
        assert!(texts.contains(&"package left-pad is vetoed by the owner"));
    }

    #[tokio::test]
    async fn a_staged_private_file_is_a_privacy_finding() {
        let found =
            staged_findings("staged-private", &[("private/notes.md", "plans\n")], &[]).await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::Privacy);
        assert!(
            found[0]
                .text
                .starts_with("private/notes.md is under private")
        );
    }

    #[tokio::test]
    async fn a_linked_repository_is_checked_with_its_prefix() {
        let main = staged_repo("staged-main", &[("src/a.txt", "fine\n")]);
        let shared = staged_repo("staged-shared", &[("private/x.md", "plans\n")]);
        let extra = [("shared/".to_owned(), shared.clone())];
        let found = check_staged(&main, &extra, &[], &allowed(), &[]).await;
        let _ = std::fs::remove_dir_all(&main);
        let _ = std::fs::remove_dir_all(&shared);
        let found = found.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::Privacy);
        assert!(found[0].text.starts_with("shared/private/x.md is under"));
    }

    #[tokio::test]
    async fn a_linked_repository_called_private_takes_its_own_files() {
        let main = staged_repo("linked-private-main", &[("src/a.txt", "fine\n")]);
        let notes = staged_repo(
            "linked-private-notes",
            &[("docs/plan.md", "plans\n"), ("private/x.md", "more\n")],
        );
        let extra = [("private/".to_owned(), notes.clone())];
        let links = ["private".to_owned()];
        let found = check_staged(&main, &extra, &links, &allowed(), &[]).await;
        let _ = std::fs::remove_dir_all(&main);
        let _ = std::fs::remove_dir_all(&notes);
        let found = found.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].text.starts_with("private/private/x.md is under"));
    }

    #[tokio::test]
    async fn a_clean_staged_change_passes() {
        let found = staged_findings("staged-clean", &[("src/a.txt", "fine\n")], &[]).await;
        assert!(found.is_empty(), "{found:?}");
        let pass = pass_if_clean(&found).unwrap();
        assert!(!pass.skipped());
    }

    #[test]
    fn findings_give_no_pass() {
        let found = vec![Finding::new(Rule::Secret, "one")];
        assert_eq!(pass_if_clean(&found).unwrap_err(), found);
    }

    #[test]
    fn vigia_is_not_required_only_when_unexposed_and_security_is_off() {
        assert!(not_required(true, false).is_none());
        assert!(not_required(false, true).is_none());
        assert!(not_required(true, true).is_none());
        let pass = not_required(false, false).unwrap();
        assert!(pass.skipped());
    }

    #[test]
    fn the_findings_are_one_note() {
        let found = vec![
            Finding::new(Rule::Secret, "one"),
            Finding::new(Rule::Licence, "two"),
        ];
        assert_eq!(summary(&found), "one\ntwo");
    }
}
