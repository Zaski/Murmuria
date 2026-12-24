//! Vigía: what must hold before a task's commit reaches the base branch and before anything is pushed. It answers
//! with findings, each a line in English for the task's history, and stops the integration when there is one:
//! - secrets and local data in the files the range changes, and personal e-mails in its authors (the secrets
//!   lookout's rules);
//! - signature lines in a commit message (`Co-authored-by`, `Generated with`): the owner is the only signature;
//! - privacy: no tracked path under a linked folder (the project's private notes and local instructions), nor
//!   under `private/`;
//! - licences: only for the packages that are new compared with the base. Cargo, npm and pnpm lockfiles are read;
//!   a licence outside the allowed list, or none at all, stops it.
//!
//! Task 8 (a mandatory Vigía in the review chain) can use the same `check`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::pipeline::git;

/// What a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Secret,
    Signature,
    Privacy,
    Licence,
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

/// The licences of what the change adds to the lockfiles, or the findings that say they could not be read.
async fn licences_of_change(
    repo: &Path,
    base: &str,
    tip: &str,
    changed: &[String],
    allowed: &[String],
) -> Vec<Finding> {
    let mut out = Vec::new();
    for path in changed {
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
        let at: PathBuf = repo.join(dir);
        let unread = |why: String| {
            Finding::new(
                Rule::Licence,
                format!("The licences of the new dependencies in {path} could not be read: {why}"),
            )
        };
        match file {
            "Cargo.lock" => {
                let new =
                    new_cargo_packages(&show(repo, base, path).await, &show(repo, tip, path).await);
                if new.is_empty() {
                    continue;
                }
                let listed = tool_output(
                    &at,
                    "cargo",
                    &["metadata", "--format-version", "1", "--locked", "--offline"],
                )
                .await
                .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
                match listed {
                    Ok(meta) => out.extend(licence_findings(
                        &with_licences(new, &cargo_licences(&meta)),
                        allowed,
                    )),
                    Err(why) => out.push(unread(why)),
                }
            }
            "package-lock.json" => {
                let new =
                    new_npm_packages(&show(repo, base, path).await, &show(repo, tip, path).await);
                out.extend(licence_findings(&new, allowed));
            }
            "pnpm-lock.yaml" => {
                let new =
                    new_pnpm_packages(&show(repo, base, path).await, &show(repo, tip, path).await);
                if new.is_empty() {
                    continue;
                }
                let listed = tool_output(&at, "pnpm", &["licenses", "list", "--json"])
                    .await
                    .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
                match listed {
                    Ok(listing) => out.extend(licence_findings(
                        &with_licences(new, &pnpm_licences(&listing)),
                        allowed,
                    )),
                    Err(why) => out.push(unread(why)),
                }
            }
            _ => {}
        }
    }
    out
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
/// (a push of the base branch). An Err is a git failure that left the range unchecked, which also stops the task.
pub async fn check(
    repo: &Path,
    base: &str,
    tip: &str,
    links: &[String],
    allowed: &[String],
    licences: bool,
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

    if licences {
        let locks: Vec<String> = changed
            .iter()
            .filter(|p| {
                let file = p.rsplit('/').next().unwrap_or(p);
                ["Cargo.lock", "package-lock.json", "pnpm-lock.yaml"].contains(&file)
            })
            .cloned()
            .collect();
        found.extend(licences_of_change(repo, base, tip, &locks, allowed).await);
    }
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

    #[test]
    fn the_findings_are_one_note() {
        let found = vec![
            Finding::new(Rule::Secret, "one"),
            Finding::new(Rule::Licence, "two"),
        ];
        assert_eq!(summary(&found), "one\ntwo");
    }
}
