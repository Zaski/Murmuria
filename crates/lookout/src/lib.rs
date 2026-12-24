//! Secrets lookout: stops a commit or push that would leak credentials or local data, in every exposed project,
//! Murmuria included. It can never be switched off (record 0003).
//!
//! What it catches: provider keys and tokens, private keys, JWTs, credentials in URLs,
//! assigned secrets with real entropy, personal paths, e-mail addresses, files that must never be published (local
//! data, keys, cookies, databases) and personal e-mails in commit authors. A line can be allowed on purpose with
//! [`ALLOW_MARK`] and the reason on the same line.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

/// Marker that allows one line on purpose. The reason goes on the same line.
pub const ALLOW_MARK: &str = "murmuria: allow-secret";

/// Extensions never read as text.
const SKIP_EXT: &[&str] = &[
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "ico",
    "woff",
    "woff2",
    "ttf",
    "mp3",
    "mp4",
    "gguf",
    "safetensors",
];

/// Language of the messages people read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

impl Lang {
    /// `MURMURIA_LANG`, then `LC_ALL`, `LC_MESSAGES` and `LANG`; English when none says Spanish.
    pub fn from_env() -> Self {
        ["MURMURIA_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty())
            .map_or(Lang::En, |v| {
                if v.to_lowercase().starts_with("es") {
                    Lang::Es
                } else {
                    Lang::En
                }
            })
    }

    fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
        }
    }
}

/// What a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    AnthropicKey,
    OpenRouterKey,
    OpenAiKey,
    XaiKey,
    GroqKey,
    GoogleKey,
    GithubToken,
    HuggingFaceToken,
    AwsKey,
    SlackToken,
    StripeKey,
    PrivateKey,
    Jwt,
    UrlCredentials,
    AssignedSecret,
    PersonalPath,
    Email,
    LocalFile,
    AuthorEmail,
}

impl Rule {
    pub fn label(self, lang: Lang) -> &'static str {
        use Rule::*;
        let (en, es) = match self {
            AnthropicKey => ("Anthropic key", "clave de Anthropic"),
            OpenRouterKey => ("OpenRouter key", "clave de OpenRouter"),
            OpenAiKey => ("OpenAI key", "clave de OpenAI"),
            XaiKey => ("xAI key", "clave de xAI"),
            GroqKey => ("Groq key", "clave de Groq"),
            GoogleKey => ("Google key", "clave de Google"),
            GithubToken => ("GitHub token", "token de GitHub"),
            HuggingFaceToken => ("Hugging Face token", "token de Hugging Face"),
            AwsKey => ("AWS key", "clave de AWS"),
            SlackToken => ("Slack token", "token de Slack"),
            StripeKey => ("Stripe key", "clave de Stripe"),
            PrivateKey => ("private key", "clave privada"),
            Jwt => ("JWT token", "token JWT"),
            UrlCredentials => (
                "user and password in a URL",
                "usuario y contraseña en una URL",
            ),
            AssignedSecret => ("assigned secret", "secreto asignado"),
            PersonalPath => ("personal path", "ruta personal"),
            Email => ("e-mail address", "correo electrónico"),
            LocalFile => (
                "local file that must not be published",
                "archivo local que no debe publicarse",
            ),
            AuthorEmail => (
                "personal e-mail in the commit author",
                "correo personal en el autor del commit",
            ),
        };
        if lang == Lang::Es { es } else { en }
    }
}

/// One possible leak. `line` is 0 when it is about a whole file or a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub rule: Rule,
    /// The first characters only, so the report never repeats the secret.
    pub masked: String,
}

struct Rules {
    text: Vec<(Rule, Regex)>,
    placeholder: Regex,
    email_ok: Regex,
    bad_file: Regex,
}

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    use Rule::*;
    // Some patterns are split so this file does not match itself.
    let text = [
        (AnthropicKey, r"sk-ant-[A-Za-z0-9_\-]{20,}".to_string()),
        (OpenRouterKey, r"sk-or-v1-[a-f0-9]{40,}".to_string()),
        (OpenAiKey, r"sk-(?:proj-|svcacct-)?[A-Za-z0-9_\-]{32,}".to_string()),
        (XaiKey, r"xai-[A-Za-z0-9]{40,}".to_string()),
        (GroqKey, r"gsk_[A-Za-z0-9]{40,}".to_string()),
        (GoogleKey, r"AIza[0-9A-Za-z_\-]{35}".to_string()),
        (GithubToken, r"(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}".to_string()),
        (HuggingFaceToken, r"\bhf_[A-Za-z0-9]{30,}".to_string()),
        (AwsKey, r"\bAKIA[0-9A-Z]{16}\b".to_string()),
        (SlackToken, r"\bxox[baprs]-[A-Za-z0-9-]{10,}".to_string()),
        (StripeKey, r"\b[sr]k_live_[A-Za-z0-9]{20,}".to_string()),
        (PrivateKey, ["-----BEGIN ", r"(?:[A-Z]+ )*PRIVATE KEY-----"].concat()),
        (Jwt, r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}".to_string()),
        (UrlCredentials, r#"\b[a-z][a-z0-9+.-]*://[^/\s:@"']{2,}:[^/\s:@"']{3,}@[\w.-]+"#.to_string()),
        (
            AssignedSecret,
            r#"(?i)\b(?:api[_-]?key|secret|token|password|passwd|pwd|auth[_-]?token|cookie)\b["']?\s*[:=]\s*["']([^"'\s]{12,})["']"#
                .to_string(),
        ),
        (
            PersonalPath,
            r#"\b[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s"'*<>|]+|/home/[a-z_][a-z0-9_-]*/|/Users/[A-Za-z0-9_.-]+/"#.to_string(),
        ),
        (Email, r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b".to_string()),
    ]
    .into_iter()
    .map(|(r, p)| (r, Regex::new(&p).expect("lookout rule")))
    .collect();
    Rules {
        text,
        placeholder: Regex::new(
            r"(?i)^(tu[-_ ]?clave|your[-_ ]?(api[-_ ]?)?key|x{4,}|\*{4,}|changeme|example|dummy|test|\$\{.*\}|<.*>|%.*%)$",
        )
        .expect("placeholder"),
        email_ok: Regex::new(r"(?i)@(users\.noreply\.github\.com|anthropic\.com|example\.(com|org)|localhost)$")
            .expect("email_ok"),
        bad_file: Regex::new(concat!(
            r"(?i)(^|/)(\.env(\.[^/]*)?|[^/]*\.(pem|key|p12|pfx|kdbx|sqlite3?|db)|id_(rsa|ed25519|ecdsa)[^/]*|",
            r"[^/]*cookies?[^/]*|credentials[^/]*\.json|[^/]*secrets?[^/]*\.(json|ya?ml|toml|txt)|",
            r"\.?netrc|\.git-credentials|data/.*|\.claude/.*)$"
        ))
        .expect("bad_file"),
    }
});

/// Shannon entropy in bits per character: real secrets are random, placeholders are not.
pub fn entropy(s: &str) -> f64 {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return 0.0;
    }
    let n = chars.len() as f64;
    let mut counts = std::collections::HashMap::new();
    for c in &chars {
        *counts.entry(*c).or_insert(0usize) += 1;
    }
    counts
        .values()
        .map(|&c| c as f64 / n)
        .map(|p| -p * p.log2())
        .sum()
}

/// The first three characters (one for short values) and an ellipsis.
pub fn mask(s: &str) -> String {
    let s = s.trim();
    let keep = if s.chars().count() > 10 { 3 } else { 1 };
    s.chars().take(keep).chain(['…']).collect()
}

/// Whether an e-mail may be published: GitHub's anonymous address and example domains.
pub fn email_allowed(email: &str) -> bool {
    RULES.email_ok.is_match(email)
}

/// Scan one text file.
pub fn scan_text(path: &str, text: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.contains(ALLOW_MARK) {
            continue;
        }
        for (rule, rx) in &RULES.text {
            for caps in rx.captures_iter(line) {
                let val = caps
                    .get(1)
                    .or_else(|| caps.get(0))
                    .map_or("", |m| m.as_str());
                if *rule == Rule::AssignedSecret
                    && (RULES.placeholder.is_match(val) || entropy(val) < 3.0)
                {
                    continue;
                }
                if *rule == Rule::Email && email_allowed(val) {
                    continue;
                }
                out.push(Finding {
                    path: path.to_string(),
                    line: i + 1,
                    rule: *rule,
                    masked: mask(val),
                });
            }
        }
    }
    out
}

/// Scan one file as Git stores it: forbidden file names first, binaries skipped, the rest as text.
pub fn scan_blob(path: &str, data: &[u8]) -> Vec<Finding> {
    if RULES.bad_file.is_match(&path.replace('\\', "/")) {
        return vec![Finding {
            path: path.to_string(),
            line: 0,
            rule: Rule::LocalFile,
            masked: path.to_string(),
        }];
    }
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if SKIP_EXT.contains(&ext.as_str()) || data[..data.len().min(8192)].contains(&0) {
        return Vec::new();
    }
    scan_text(path, &String::from_utf8_lossy(data))
}

/// A Git command that failed.
#[derive(Debug)]
pub struct GitError(pub String);

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "git: {}", self.0)
    }
}

impl std::error::Error for GitError {}

fn git(repo: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| GitError(e.to_string()))?;
    if !out.status.success() {
        return Err(GitError(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    Ok(out.stdout)
}

fn git_text(repo: &Path, args: &[&str]) -> Result<String, GitError> {
    git(repo, args).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// What a commit would add.
pub fn scan_staged(repo: &Path) -> Result<Vec<Finding>, GitError> {
    let mut found = Vec::new();
    for path in git_text(
        repo,
        &[
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACMR",
            "-z",
        ],
    )?
    .split('\0')
    {
        if !path.is_empty() {
            found.extend(scan_blob(path, &git(repo, &["show", &format!(":{path}")])?));
        }
    }
    Ok(found)
}

/// Every file of a revision.
pub fn scan_tree(repo: &Path, rev: &str) -> Result<Vec<Finding>, GitError> {
    let mut found = Vec::new();
    for path in git_text(repo, &["ls-tree", "-r", "--name-only", "-z", rev])?.split('\0') {
        if !path.is_empty() {
            found.extend(scan_blob(
                path,
                &git(repo, &["show", &format!("{rev}:{path}")])?,
            ));
        }
    }
    Ok(found)
}

/// Commits publish their author's e-mail: only the anonymous GitHub one is accepted.
pub fn scan_authors(repo: &Path, range: &[String]) -> Result<Vec<Finding>, GitError> {
    let mut args = vec!["log", "--format=%h%x09%ae%x09%ce"];
    args.extend(range.iter().map(String::as_str));
    let mut found = Vec::new();
    for line in git_text(repo, &args)?.lines() {
        let mut parts = line.split('\t');
        let hash = parts.next().unwrap_or("");
        let mut mails: Vec<&str> = parts.collect();
        mails.sort_unstable();
        mails.dedup();
        for m in mails {
            if !email_allowed(m) {
                found.push(Finding {
                    path: format!("commit {hash}"),
                    line: 0,
                    rule: Rule::AuthorEmail,
                    masked: mask(m),
                });
            }
        }
    }
    Ok(found)
}

fn all_zeros(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c == '0')
}

/// Everything a push would publish: the tree of each pushed revision and the authors of its new commits. `stdin` is
/// what Git gives a pre-push hook ("local_ref local_sha remote_ref remote_sha" lines); empty means HEAD.
pub fn scan_push(repo: &Path, stdin: &[String]) -> Result<Vec<Finding>, GitError> {
    let mut revs: Vec<(String, Option<String>)> = stdin
        .iter()
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p.len() == 4 && !all_zeros(p[1])).then(|| (p[1].to_string(), Some(p[3].to_string())))
        })
        .collect();
    if revs.is_empty() {
        revs.push(("HEAD".to_string(), None));
    }
    let mut found = Vec::new();
    for (local, remote) in revs {
        found.extend(scan_tree(repo, &local)?);
        let range = match remote {
            Some(r) if !all_zeros(&r) => vec![format!("{r}..{local}")],
            _ => vec![local.clone()],
        };
        found.extend(scan_authors(repo, &range)?);
    }
    Ok(found)
}

/// Install the pre-commit and pre-push hooks that run `exe` (this lookout) in `repo`.
pub fn install(repo: &Path, exe: &Path, lang: Lang) -> Result<Vec<PathBuf>, GitError> {
    let rel = git_text(repo, &["rev-parse", "--git-path", "hooks"])?;
    let hooks = PathBuf::from(rel.trim());
    let hooks = if hooks.is_absolute() {
        hooks
    } else {
        repo.join(hooks)
    };
    std::fs::create_dir_all(&hooks).map_err(|e| GitError(e.to_string()))?;
    let exe = exe.to_string_lossy().replace('\\', "/");
    let mut written = Vec::new();
    for kind in ["pre-commit", "pre-push"] {
        let body = format!(
            "#!/bin/sh\n# Murmuria: secrets lookout\nMURMURIA_LANG={} exec \"{exe}\" --hook {kind} \"$(git rev-parse --show-toplevel)\"\n",
            lang.code()
        );
        let path = hooks.join(kind);
        std::fs::write(&path, body).map_err(|e| GitError(e.to_string()))?;
        written.push(path);
    }
    Ok(written)
}

/// The report people read. Returns the process exit code: 0 clean, 1 blocked.
pub fn report(found: &[Finding], what: &str, lang: Lang) -> (String, i32) {
    let es = lang == Lang::Es;
    if found.is_empty() {
        let msg = if es {
            format!("Vigía de secretos: {what} limpio.")
        } else {
            format!("Secrets lookout: {what} is clean.")
        };
        return (msg, 0);
    }
    let mut out = if es {
        format!(
            "Vigía de secretos: BLOQUEADO. {} posible(s) fuga(s) en {what}:\n",
            found.len()
        )
    } else {
        format!(
            "Secrets lookout: BLOCKED. {} possible leak(s) in {what}:\n",
            found.len()
        )
    };
    for f in found {
        let at = if f.line > 0 {
            format!(":{}", f.line)
        } else {
            String::new()
        };
        out.push_str(&format!(
            "  {}{at}  {}  ({})\n",
            f.path,
            f.rule.label(lang),
            f.masked
        ));
    }
    out.push_str(&if es {
        format!(
            "Quita el dato (o muévelo a data/ o a una variable de entorno) y vuelve a intentarlo. Si es un falso positivo, añade «{ALLOW_MARK}» y el motivo en esa línea."
        )
    } else {
        format!(
            "Remove it (or move it to data/ or an environment variable) and try again. If it is a false positive, add \"{ALLOW_MARK}\" and the reason on that line."
        )
    });
    (out, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fixtures are built at run time, so this file never holds a string the lookout would block.
    fn rep(c: char, n: usize) -> String {
        std::iter::repeat_n(c, n).collect()
    }

    fn rules(text: &str) -> Vec<Rule> {
        scan_text("f.txt", text)
            .into_iter()
            .map(|f| f.rule)
            .collect()
    }

    #[test]
    fn provider_keys_are_found() {
        assert_eq!(
            rules(&format!("k = {}{}", "sk-ant-", rep('a', 30))),
            vec![Rule::AnthropicKey, Rule::OpenAiKey]
        );
        assert!(rules(&format!("{}{}", "gsk_", rep('B', 44))).contains(&Rule::GroqKey));
        assert!(rules(&format!("{}{}", "ghp_", rep('c', 36))).contains(&Rule::GithubToken));
        assert!(rules(&format!("{}{}", "AKIA", rep('Q', 16))).contains(&Rule::AwsKey));
        assert!(
            rules(&format!("{}{}", "-----BEGIN RSA PRIVATE", " KEY-----"))
                .contains(&Rule::PrivateKey)
        );
    }

    #[test]
    fn assigned_secret_needs_entropy_and_no_placeholder() {
        let real = format!("api_key = \"{}\"", "q8Zr2LmX0vTn4Kd7");
        assert_eq!(rules(&real), vec![Rule::AssignedSecret]);
        assert!(rules("api_key = \"your_api_key\"").is_empty());
        assert!(rules(&format!("password = \"{}\"", rep('x', 16))).is_empty());
        assert!(
            rules("token = \"aaaaaaaaaaaaaaaa\"").is_empty(),
            "low entropy"
        );
    }

    #[test]
    fn personal_paths_and_emails() {
        let win = format!("C:{0}Users{0}someone{0}file", '\\');
        assert_eq!(rules(&win), vec![Rule::PersonalPath]);
        assert_eq!(
            rules(&format!("{}{}", "/home/someone", "/x")),
            vec![Rule::PersonalPath]
        );
        assert_eq!(
            rules(&format!("{}@{}", "person", "mail.org")),
            vec![Rule::Email]
        );
        assert!(rules(&format!("{}@{}", "1+bot", "users.noreply.github.com")).is_empty());
        assert!(rules(&format!("{}@{}", "a", "example.com")).is_empty());
    }

    #[test]
    fn allow_mark_skips_the_line() {
        let line = format!(
            "{}@{} // {ALLOW_MARK}: public contact",
            "person", "mail.org"
        );
        assert!(rules(&line).is_empty());
    }

    #[test]
    fn findings_carry_line_numbers_and_masks() {
        let f = scan_text("a.md", &format!("ok\n{}@{}\n", "person", "mail.org"));
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].line, f[0].masked.as_str()), (2, "per…"));
        assert_eq!(mask("abc"), "a…");
    }

    #[test]
    fn forbidden_files_and_binaries() {
        for p in [
            ".env",
            "conf/.env.local",
            "data/murmuria.db",
            "keys/id_ed25519",
            "x/cookies.txt",
            "credentials-prod.json",
            // Where Murmuria keeps provider keys in its data folder.
            "provider-secrets.json",
            "backup/provider-secrets.json",
        ] {
            assert_eq!(
                scan_blob(p, b"hello").first().map(|f| f.rule),
                Some(Rule::LocalFile),
                "{p}"
            );
        }
        assert_eq!(
            scan_blob("data\\config.json", b"{}").len(),
            1,
            "Windows separators"
        );
        let leak = format!("{}@{}", "person", "mail.org");
        assert!(scan_blob("logo.png", leak.as_bytes()).is_empty());
        let mut bin = leak.clone().into_bytes();
        bin.insert(0, 0);
        assert!(scan_blob("blob.bin", &bin).is_empty());
        assert_eq!(scan_blob("notes.md", leak.as_bytes()).len(), 1);
    }

    #[test]
    fn entropy_tells_random_from_repeated() {
        assert_eq!(entropy("aaaa"), 0.0);
        assert!(entropy("q8Zr2LmX0vTn4Kd7") > 3.0);
    }

    #[test]
    fn report_is_localised_and_never_shows_the_secret() {
        let f = scan_text("a.md", &format!("{}@{}", "person", "mail.org"));
        let (es, code) = report(&f, "el commit", Lang::Es);
        assert_eq!(code, 1);
        assert!(
            es.contains("BLOQUEADO")
                && es.contains("correo electrónico")
                && !es.contains("mail.org")
        );
        let (en, code) = report(&[], "the commit", Lang::En);
        assert_eq!(
            (en.as_str(), code),
            ("Secrets lookout: the commit is clean.", 0)
        );
    }

    /// A real repository: staged files, the pushed tree and commit authors.
    #[test]
    fn scans_a_real_git_repository() {
        let dir = std::env::temp_dir().join(format!("mu-lookout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&dir)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        run(&["init", "-q"]);
        run(&["config", "user.name", "Test"]);
        run(&[
            "config",
            "user.email",
            &format!("{}@{}", "1+test", "users.noreply.github.com"),
        ]);
        std::fs::write(dir.join("ok.txt"), "nothing here").unwrap();
        std::fs::write(dir.join("leak.txt"), format!("{}@{}", "person", "mail.org")).unwrap();
        run(&["add", "."]);
        let staged = scan_staged(&dir).unwrap();
        assert_eq!(
            staged.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            vec!["leak.txt"]
        );
        run(&["commit", "-q", "-m", "x"]);
        assert_eq!(
            scan_push(&dir, &[]).unwrap().len(),
            1,
            "tree leak, clean author"
        );
        run(&[
            "config",
            "user.email",
            &format!("{}@{}", "someone", "mail.org"),
        ]);
        run(&["commit", "-q", "--allow-empty", "-m", "y"]);
        let push = scan_push(&dir, &[]).unwrap();
        assert!(push.iter().any(|f| f.rule == Rule::AuthorEmail));
        let hooks = install(&dir, Path::new("/opt/murmuria-lookout"), Lang::Es).unwrap();
        let body = std::fs::read_to_string(&hooks[0]).unwrap();
        assert!(body.contains("MURMURIA_LANG=es exec \"/opt/murmuria-lookout\" --hook pre-commit"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
