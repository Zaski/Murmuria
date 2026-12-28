//! Project direction's rules as pure code: the vocabulary of a plan, the project templates, the check of Rumbo's
//! answer against the request and the project's departments, the usage estimate and when a plan waits for the
//! owner's go-ahead. The model proposes; this code decides what is kept.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::departments::{DepartmentView, Source};
use crate::requests::{NOT_HINTED, RequestView, normalise};
use crate::usage::WindowUse;
use crate::work::{DECISION_KINDS, NewDecision, NewOption, NewTask};

/// How big a request is.
pub const SIZES: &[&str] = &["question", "script", "improvement", "project"];
/// What kind of work it is; more than one is a mix.
pub const TYPES: &[&str] = &[
    "software", "web", "video", "art", "research", "content", "game",
];
pub const CRITICALITY: &[&str] = &["low", "normal", "high"];
/// How the convened heads work together: one after another, or discussing the plan first.
pub const COORDINATION: &[&str] = &["relay", "council"];
pub const TASK_SIZES: &[&str] = &["small", "normal", "large"];
/// What a choice made for the owner is about, besides an open item (`open:<n>`).
pub const ABOUT: &[&str] = &["team", "coordination", "template", "scope", "other"];
/// How a choice made for the owner was reached.
pub const BASES: &[&str] = &["alone", "heads", "specialist"];
pub const RULINGS: &[&str] = &["accepted", "partly", "rejected"];

/// A council has at most this many rounds of objections (record 0003's brakes).
pub const MAX_COUNCIL_ROUNDS: u32 = 2;
pub const MAX_CONSULTS: usize = 3;
pub const MAX_TASKS: usize = 12;
pub const MAX_DECISIONS: usize = 5;
pub const MAX_OBJECTIONS: usize = 5;
/// A request whose estimate reaches this share of the week waits for the owner's go-ahead.
pub const KICKOFF_WEEK_PCT: f64 = 10.0;
/// Heads and specialists called at once.
pub const PARALLEL_CALLS: usize = 3;

const SUMMARY_CHARS: usize = 800;
const WHY_CHARS: usize = 300;
const ASSIGNMENT_CHARS: usize = 1500;
const CONTEXT_CHARS: usize = 4000;
const OBJECTIVE_CHARS: usize = 4000;
const TITLE_CHARS: usize = 120;
const TEXT_CHARS: usize = 1500;

/// What a task of each size costs when nothing better is known (US dollars).
pub const DEFAULT_COSTS: [(&str, f64); 3] = [("small", 0.75), ("normal", 3.0), ("large", 9.0)];
/// How many finished tasks of a size a median needs.
pub const MIN_SAMPLES: usize = 3;

/// A project template: the team a kind of project usually needs, in relay order, and how its heads coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    pub key: &'static str,
    pub departments: &'static [&'static str],
    pub coordination: &'static str,
}

pub const TEMPLATES: &[Template] = &[
    Template {
        key: "web",
        departments: &[
            "product",
            "uiux",
            "art",
            "content",
            "engineering",
            "quality",
            "security",
        ],
        coordination: "council",
    },
    Template {
        key: "video",
        departments: &["audiovisual", "content", "quality"],
        coordination: "relay",
    },
    Template {
        key: "app",
        departments: &[
            "product",
            "research",
            "uiux",
            "art",
            "content",
            "engineering",
            "docs",
            "quality",
            "security",
            "operations",
            "analytics",
        ],
        coordination: "council",
    },
    Template {
        key: "game",
        departments: &[
            "gamedesign",
            "art",
            "audiovisual",
            "engineering",
            "content",
            "quality",
        ],
        coordination: "council",
    },
    Template {
        key: "software",
        departments: &["engineering", "docs", "quality", "security"],
        coordination: "relay",
    },
];

pub fn template(key: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.key == key)
}

/// One template as a line for Rumbo: «web: product, uiux, …; council».
pub fn template_line(t: &Template) -> String {
    format!(
        "{}: {}; {}",
        t.key,
        t.departments.join(", "),
        t.coordination
    )
}

// ---- What Rumbo answers -------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub size: String,
    pub types: Vec<String>,
    pub criticality: String,
    pub template: String,
    pub coordination: String,
    pub summary: String,
    pub owner_summary: String,
    pub needs_owner: bool,
    pub team: Vec<TeamAnswer>,
    pub left_out: Vec<LeftOut>,
    pub tasks: Vec<TaskAnswer>,
    pub decisions: Vec<DecisionAnswer>,
    pub consult: Vec<ConsultAsk>,
    pub rulings: Vec<Ruling>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TeamAnswer {
    pub department: String,
    pub why: String,
    pub owner_why: String,
    pub points: Vec<String>,
    pub assignment: String,
    pub context: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct LeftOut {
    pub department: String,
    pub why: String,
    pub owner_why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TaskAnswer {
    pub department: String,
    pub title: String,
    pub objective: String,
    pub done_when: String,
    pub size: String,
    /// Earlier tasks of the same list (1 is the first) that must be done first.
    pub after: Vec<i64>,
    pub gives: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct OptionAnswer {
    pub label: String,
    pub summary: String,
    pub details: String,
    pub pros: String,
    pub cons: String,
    pub recommended: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DecisionAnswer {
    pub title: String,
    pub summary: String,
    pub context: String,
    pub kind: String,
    pub recommendation: String,
    pub options: Vec<OptionAnswer>,
    /// `open:<n>` (the request's n-th open item), team, coordination, template, scope or other.
    pub about: String,
    pub basis: String,
    /// Product direction, money or anything hard to undo: only the owner may settle it.
    pub owner_level: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConsultAsk {
    pub department: String,
    pub specialty: String,
    pub question: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Ruling {
    /// C1, C2…: the objection's code.
    pub objection: String,
    pub ruling: String,
    pub reason: String,
}

/// A head's answer in a council round.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct HeadAnswer {
    pub agree: bool,
    pub objections: Vec<Objection>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Objection {
    pub about: String,
    pub evidence: String,
    pub change: String,
}

/// A specialist's answer to Rumbo's one question.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SpecialistAnswer {
    pub answer: String,
    pub evidence: String,
}

// ---- The plan the code keeps --------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Member {
    pub department: String,
    /// convened, left_out or unavailable (dismissed comes later, when its work is done).
    pub state: String,
    pub from_template: bool,
    pub why: String,
    pub owner_why: String,
    pub points: Vec<String>,
    pub assignment: String,
    pub context: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PlannedTask {
    pub department: String,
    /// In the owner's language.
    pub title: String,
    pub objective: String,
    pub done_when: String,
    pub size: String,
    /// Earlier tasks of the plan (1 is the first).
    pub after: Vec<usize>,
    /// What the owner gets from it, in one sentence of theirs.
    pub gives: String,
    /// How much it is worth to the owner: high, medium or low.
    pub value: String,
}

/// A choice Rumbo made, or proposes, for the owner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Behalf {
    pub decision: NewDecision,
    pub about: String,
    pub owner_level: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Plan {
    pub size: String,
    pub types: Vec<String>,
    pub criticality: String,
    pub template: String,
    pub coordination: String,
    pub summary: String,
    pub owner_summary: String,
    pub needs_owner: bool,
    /// In relay order: the convened heads first, then those left out or not available.
    pub team: Vec<Member>,
    pub tasks: Vec<PlannedTask>,
    #[serde(skip)]
    pub decisions: Vec<Behalf>,
    #[serde(skip)]
    pub consult: Vec<ConsultAsk>,
    /// Point codes no convened head covers.
    pub uncovered: Vec<String>,
    /// Open items no decision settles.
    pub unsettled: Vec<String>,
}

impl Plan {
    pub fn convened(&self) -> impl Iterator<Item = &Member> {
        self.team.iter().filter(|m| m.state == "convened")
    }

    pub fn member(&self, department: &str) -> Option<&Member> {
        self.team.iter().find(|m| m.department == department)
    }

    /// Whether any choice in it is the owner's to make.
    pub fn owner_level(&self) -> bool {
        self.needs_owner || self.decisions.iter().any(|d| d.owner_level)
    }
}

/// What the answer is checked against.
#[derive(Debug, Clone, Copy)]
pub struct FitContext<'a> {
    pub request: &'a RequestView,
    /// The project's departments with their state for this request.
    pub departments: &'a [DepartmentView],
    pub exposed: bool,
    /// The titles of choices the owner fixed for this request: never recorded again.
    pub fixed: &'a [String],
    /// Rumbo's first call: only then may he ask specialists.
    pub first_call: bool,
    pub consulted: bool,
    pub council_held: bool,
}

/// Why an answer cannot become a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    NoTeam,
    NoTask,
    NoSummary,
}

impl Unusable {
    /// What Rumbo is told when asked again.
    pub fn reason(self) -> &'static str {
        match self {
            Unusable::NoTeam => {
                "The plan convenes no department that works in this project: convene at least one."
            }
            Unusable::NoTask => {
                "The plan has no task for a convened department: write at least one task."
            }
            Unusable::NoSummary => "The plan has no summary: write one.",
        }
    }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].trim_end().to_owned(),
        None => s.to_owned(),
    }
}

fn pick(value: &str, allowed: &[&str], default: &str) -> String {
    let v = value.trim().to_ascii_lowercase();
    if allowed.contains(&v.as_str()) {
        v
    } else {
        default.to_owned()
    }
}

/// `es` for a Spanish-speaking owner, else English: the few texts the code writes for the owner itself.
pub fn owner_text(language: &str, en: &str, es: &str) -> String {
    if language.starts_with("es") || language.starts_with("ca") || language.starts_with("gl") {
        es.to_owned()
    } else {
        en.to_owned()
    }
}

fn key(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// A department the owner switched off for this request or the project.
fn unavailable(d: &DepartmentView) -> bool {
    !d.active && d.source == Source::Owner
}

/// The specialists Rumbo may ask: only on his first call, at most three, each of a department that works in the
/// project and is available, with a question.
pub fn consults(a: &Answer, ctx: &FitContext) -> Vec<ConsultAsk> {
    if !ctx.first_call {
        return Vec::new();
    }
    let mut out: Vec<ConsultAsk> = Vec::new();
    for c in &a.consult {
        let k = key(&c.department);
        let question = clip(&c.question, TEXT_CHARS);
        let usable = ctx
            .departments
            .iter()
            .any(|d| d.key == k && !NOT_HINTED.contains(&k.as_str()) && !unavailable(d));
        if out.len() == MAX_CONSULTS || question.is_empty() || !usable {
            continue;
        }
        out.push(ConsultAsk {
            department: k,
            specialty: clip(&c.specialty, TITLE_CHARS),
            question,
        });
    }
    out
}

/// Check Rumbo's answer and keep what holds (see the module's rules), or say why nothing usable is left.
pub fn fit(a: &Answer, ctx: &FitContext) -> Result<Plan, Unusable> {
    let r = ctx.request;
    let lang = r.language.as_str();
    let known = |k: &str| {
        ctx.departments
            .iter()
            .find(|d| d.key == k && !NOT_HINTED.contains(&k))
    };
    let size = pick(&a.size, SIZES, "improvement");
    let criticality = pick(&a.criticality, CRITICALITY, "normal");
    let mut types: Vec<String> = Vec::new();
    for t in &a.types {
        let t = key(t);
        if TYPES.contains(&t.as_str()) && !types.contains(&t) {
            types.push(t);
        }
    }
    if types.is_empty() {
        types.push("software".into());
    }
    let tpl = template(&key(&a.template));
    let coordination = pick(
        &a.coordination,
        COORDINATION,
        tpl.map(|t| t.coordination).unwrap_or("relay"),
    );
    let in_template = |k: &str| tpl.is_some_and(|t| t.departments.contains(&k));
    let codes: Vec<&str> = r.points.iter().map(|p| p.code.as_str()).collect();

    let mut team: Vec<Member> = Vec::new();
    for t in &a.team {
        let k = key(&t.department);
        let Some(d) = known(&k) else { continue };
        if team.iter().any(|m| m.department == k) {
            continue;
        }
        let mut points: Vec<String> = Vec::new();
        for p in &t.points {
            let p = p.trim().to_ascii_uppercase();
            if codes.contains(&p.as_str()) && !points.contains(&p) {
                points.push(p);
            }
        }
        let why = clip(&t.why, WHY_CHARS);
        let owner_why = clip(&t.owner_why, WHY_CHARS);
        team.push(Member {
            state: if unavailable(d) {
                "unavailable"
            } else {
                "convened"
            }
            .into(),
            from_template: in_template(&k),
            owner_why: if owner_why.is_empty() {
                why.clone()
            } else {
                owner_why
            },
            why,
            points,
            assignment: clip(&t.assignment, ASSIGNMENT_CHARS),
            context: clip(&t.context, CONTEXT_CHARS),
            department: k,
        });
    }
    // The owner asked for a department on this request: it is convened even when Rumbo missed it.
    for d in ctx.departments {
        if d.owner == Some(true)
            && d.active
            && !NOT_HINTED.contains(&d.key.as_str())
            && !team.iter().any(|m| m.department == d.key)
        {
            team.push(Member {
                department: d.key.clone(),
                state: "convened".into(),
                from_template: in_template(&d.key),
                why: "The owner asked for this department on this request.".into(),
                owner_why: owner_text(
                    lang,
                    "You asked for this department on this request.",
                    "Lo pediste tú para este encargo.",
                ),
                ..Default::default()
            });
        }
    }
    // A published project always has Security.
    if ctx.exposed
        && let Some(d) = known("security")
        && !unavailable(d)
        && !team
            .iter()
            .any(|m| m.department == "security" && m.state == "convened")
    {
        team.retain(|m| m.department != "security");
        team.push(Member {
            department: "security".into(),
            state: "convened".into(),
            from_template: in_template("security"),
            why: "The project is published: Security checks secrets, licences and privacy before anything ships."
                .into(),
            owner_why: owner_text(
                lang,
                "The project is published: Security checks secrets, licences and privacy before anything ships.",
                "El proyecto es público: Seguridad revisa secretos, licencias y privacidad antes de publicar nada.",
            ),
            ..Default::default()
        });
    }
    for l in &a.left_out {
        let k = key(&l.department);
        if known(&k).is_none() || team.iter().any(|m| m.department == k) {
            continue;
        }
        let why = clip(&l.why, WHY_CHARS);
        let owner_why = clip(&l.owner_why, WHY_CHARS);
        team.push(Member {
            state: "left_out".into(),
            from_template: in_template(&k),
            owner_why: if owner_why.is_empty() {
                why.clone()
            } else {
                owner_why
            },
            why,
            department: k,
            ..Default::default()
        });
    }
    // What the template would bring and the plan does not.
    for k in tpl.map(|t| t.departments).unwrap_or_default() {
        let Some(d) = known(k) else { continue };
        if team.iter().any(|m| m.department == *k) {
            continue;
        }
        let (why, owner_why) = if unavailable(d) {
            (
                "The owner switched it off.".to_owned(),
                owner_text(lang, "You switched it off.", "Lo apagaste tú."),
            )
        } else {
            (
                "Not needed for this request.".to_owned(),
                owner_text(
                    lang,
                    "Not needed for this request.",
                    "No hace falta para este encargo.",
                ),
            )
        };
        team.push(Member {
            department: (*k).into(),
            state: if unavailable(d) {
                "unavailable"
            } else {
                "left_out"
            }
            .into(),
            from_template: true,
            why,
            owner_why,
            ..Default::default()
        });
    }
    // Convened heads first, in relay order; the rest after them.
    team.sort_by_key(|m| m.state != "convened");

    let covered: BTreeSet<&str> = team
        .iter()
        .filter(|m| m.state == "convened")
        .flat_map(|m| m.points.iter().map(String::as_str))
        .collect();
    let uncovered: Vec<String> = codes
        .iter()
        .filter(|c| !covered.contains(*c))
        .map(|c| (*c).to_owned())
        .collect();

    let convened: Vec<&str> = team
        .iter()
        .filter(|m| m.state == "convened")
        .map(|m| m.department.as_str())
        .collect();
    let mut tasks: Vec<PlannedTask> = Vec::new();
    // Where each answered task ended up (1-based), so `after` follows the tasks that were kept.
    let mut kept: Vec<Option<usize>> = Vec::new();
    for (i, t) in a.tasks.iter().enumerate() {
        let k = key(&t.department);
        let title = clip(&t.title, TITLE_CHARS);
        let objective = clip(&t.objective, OBJECTIVE_CHARS);
        if tasks.len() == MAX_TASKS
            || !convened.contains(&k.as_str())
            || title.is_empty()
            || objective.is_empty()
        {
            kept.push(None);
            continue;
        }
        let mut after: Vec<usize> = t
            .after
            .iter()
            .filter_map(|n| usize::try_from(*n).ok())
            .filter(|n| (1..=i).contains(n))
            .filter_map(|n| kept[n - 1])
            .collect();
        after.sort_unstable();
        after.dedup();
        tasks.push(PlannedTask {
            department: k,
            title,
            objective,
            done_when: clip(&t.done_when, TEXT_CHARS),
            size: pick(&t.size, TASK_SIZES, "normal"),
            after,
            gives: clip(&t.gives, TITLE_CHARS * 2),
            value: pick(&t.value, crate::cards::VALUES, ""),
        });
        kept.push(Some(tasks.len()));
    }

    let fixed: Vec<String> = ctx.fixed.iter().map(|f| normalise(f).text).collect();
    let mut decisions: Vec<Behalf> = Vec::new();
    for d in &a.decisions {
        if decisions.len() == MAX_DECISIONS {
            break;
        }
        let title = clip(&d.title, TITLE_CHARS);
        let norm = normalise(&title).text;
        if norm.is_empty()
            || fixed.contains(&norm)
            || decisions
                .iter()
                .any(|b| normalise(&b.decision.title).text == norm)
        {
            continue;
        }
        let mut options: Vec<&OptionAnswer> = d
            .options
            .iter()
            .filter(|o| !o.label.trim().is_empty())
            .take(4)
            .collect();
        if options.len() < 2 {
            continue;
        }
        let first = options.iter().position(|o| o.recommended).unwrap_or(0);
        let chosen = options.remove(first);
        options.insert(0, chosen);
        let about = {
            let a = key(&d.about);
            let open = a
                .strip_prefix("open:")
                .and_then(|n| n.trim().parse::<usize>().ok())
                .filter(|n| (1..=r.open_items.len()).contains(n));
            match open {
                Some(n) => format!("open:{n}"),
                None if ABOUT.contains(&a.as_str()) => a,
                None => "other".into(),
            }
        };
        let basis = match key(&d.basis).as_str() {
            "heads" if ctx.council_held => "heads",
            "specialist" if ctx.consulted => "specialist",
            _ => "alone",
        };
        let kind = key(&d.kind);
        decisions.push(Behalf {
            decision: NewDecision {
                title,
                options: options
                    .iter()
                    .enumerate()
                    .map(|(i, o)| NewOption {
                        label: clip(&o.label, TITLE_CHARS),
                        summary: clip(&o.summary, WHY_CHARS),
                        body: clip(&o.details, TEXT_CHARS),
                        pros: clip(&o.pros, WHY_CHARS),
                        cons: clip(&o.cons, WHY_CHARS),
                        recommended: i == 0,
                        ..Default::default()
                    })
                    .collect(),
                context: clip(&d.context, TEXT_CHARS),
                kind: if DECISION_KINDS.contains(&kind.as_str()) {
                    kind
                } else {
                    "process".into()
                },
                summary: clip(&d.summary, WHY_CHARS),
                recommendation: clip(&d.recommendation, WHY_CHARS),
                asked_by: "direction".into(),
                purpose: "behalf".into(),
                basis: basis.into(),
                ..Default::default()
            },
            about,
            owner_level: d.owner_level,
        });
    }
    let unsettled: Vec<String> = r
        .open_items
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let about = format!("open:{}", i + 1);
            !decisions.iter().any(|d| d.about == about)
        })
        .map(|(_, o)| o.text.clone())
        .collect();
    let consult = consults(a, ctx);
    let summary = clip(&a.summary, SUMMARY_CHARS);
    if convened.is_empty() {
        return Err(Unusable::NoTeam);
    }
    if tasks.is_empty() {
        return Err(Unusable::NoTask);
    }
    if summary.is_empty() {
        return Err(Unusable::NoSummary);
    }
    let owner_summary = clip(&a.owner_summary, SUMMARY_CHARS);
    Ok(Plan {
        size,
        types,
        criticality,
        template: tpl.map(|t| t.key.to_owned()).unwrap_or_default(),
        coordination,
        owner_summary: if owner_summary.is_empty() {
            summary.clone()
        } else {
            owner_summary
        },
        summary,
        needs_owner: a.needs_owner,
        team,
        tasks,
        decisions,
        consult,
        uncovered,
        unsettled,
    })
}

/// A plan made by the code alone, when Rumbo could not plan the request: the whole request as one task, for the
/// first department the request hints that works in the project (else Engineering).
pub fn fallback(r: &RequestView, departments: &[DepartmentView]) -> Plan {
    let lang = r.language.as_str();
    let usable = |k: &str| {
        departments
            .iter()
            .any(|d| d.key == k && !NOT_HINTED.contains(&k) && !unavailable(d))
    };
    let department = r
        .points
        .iter()
        .flat_map(|p| p.departments.iter())
        .find(|k| usable(k))
        .cloned()
        .or_else(|| usable("engineering").then(|| "engineering".to_owned()))
        .or_else(|| {
            departments
                .iter()
                .find(|d| !NOT_HINTED.contains(&d.key.as_str()) && !unavailable(d))
                .map(|d| d.key.clone())
        })
        .unwrap_or_default();
    let team = if department.is_empty() {
        Vec::new()
    } else {
        vec![Member {
            department: department.clone(),
            state: "convened".into(),
            why: "Project direction could not plan the request; it goes to one department whole."
                .into(),
            owner_why: owner_text(
                lang,
                "Planning did not work out, so one department takes the whole request.",
                "No se pudo planificar, así que un departamento se encarga del encargo entero.",
            ),
            points: r.points.iter().map(|p| p.code.clone()).collect(),
            ..Default::default()
        }]
    };
    let title = if r.summary.owner_title.trim().is_empty() {
        r.summary.title.clone()
    } else {
        r.summary.owner_title.clone()
    };
    Plan {
        size: "improvement".into(),
        types: vec!["software".into()],
        criticality: "normal".into(),
        template: String::new(),
        coordination: "relay".into(),
        summary: "Project direction could not plan this request: it is filed as one task.".into(),
        owner_summary: owner_text(
            lang,
            "Planning did not work out: the whole request is filed as one task.",
            "No se pudo planificar: el encargo entero va como una sola tarea.",
        ),
        needs_owner: false,
        team,
        tasks: vec![PlannedTask {
            department,
            title: clip(&title, TITLE_CHARS),
            objective: clip(
                &format!(
                    "Do the whole request below.\n\n{}\n\nThe owner's words:\n{}",
                    r.brief, r.original
                ),
                OBJECTIVE_CHARS,
            ),
            done_when: "Every numbered point of the request is done and checked.".into(),
            size: "normal".into(),
            after: Vec::new(),
            gives: String::new(),
            value: String::new(),
        }],
        decisions: Vec::new(),
        consult: Vec::new(),
        uncovered: Vec::new(),
        unsettled: r.open_items.iter().map(|o| o.text.clone()).collect(),
    }
}

/// Where a piece's own objective ends and what Project direction told its head begins.
pub const FROM_DIRECTION: &str = "\n\nFrom Project direction (";

/// A piece's objective as the pipeline gets it: the piece's own, then what Project direction told its head (the
/// assignment, the slice of context and the points it covers), so the head reads it with the piece. A starling never
/// gets this part: it reads only its work order.
pub fn task_objective(code: &str, t: &PlannedTask, m: Option<&Member>, r: &RequestView) -> String {
    let mut s = t.objective.clone();
    let Some(m) = m else { return s };
    s.push_str(&format!("{FROM_DIRECTION}{code}, {}):", m.department));
    if !m.assignment.is_empty() {
        s.push_str(&format!("\nAssignment: {}", m.assignment));
    }
    if !m.context.is_empty() {
        s.push_str(&format!("\nContext: {}", m.context));
    }
    if !m.points.is_empty() {
        s.push_str("\nPoints:");
        for c in &m.points {
            if let Some(p) = r.points.iter().find(|p| &p.code == c) {
                s.push_str(&format!("\n- {} {}", p.code, p.text));
            }
        }
    }
    s
}

/// The plan's tasks as the pipeline files them.
pub fn new_tasks(plan: &Plan, r: &RequestView) -> Vec<NewTask> {
    plan.tasks
        .iter()
        .map(|t| NewTask {
            title: t.title.clone(),
            objective: task_objective(&r.summary.code, t, plan.member(&t.department), r),
            done_when: t.done_when.clone(),
            size: t.size.clone(),
            department: t.department.clone(),
            after_tasks: Vec::new(),
            after_new: t.after.iter().map(|n| *n as i64).collect(),
            owner_summary: t.gives.clone(),
            value: t.value.clone(),
        })
        .collect()
}

// ---- The usage estimate -------------------------------------------------------------------------------------------

/// Where a cost comes from, the weakest first.
pub const BASIS: &[&str] = &["defaults", "house", "project"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeCost {
    pub usd: f64,
    pub basis: &'static str,
}

/// What one task of each size costs (small, normal, large).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Costs(pub [SizeCost; 3]);

impl Costs {
    pub fn of(&self, size: &str) -> SizeCost {
        let i = TASK_SIZES.iter().position(|s| *s == size).unwrap_or(1);
        self.0[i]
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// The median cost of a finished task of each size: this project's when it has enough of them, else every
/// project's, else the defaults. `samples` are (of this project, size, cost).
pub fn median_costs(samples: &[(bool, String, f64)]) -> Costs {
    let one = |size: &str, default: f64| {
        let own: Vec<f64> = samples
            .iter()
            .filter(|(mine, s, _)| *mine && s == size)
            .map(|x| x.2)
            .collect();
        if own.len() >= MIN_SAMPLES {
            return SizeCost {
                usd: median(own),
                basis: "project",
            };
        }
        let all: Vec<f64> = samples
            .iter()
            .filter(|(_, s, _)| s == size)
            .map(|x| x.2)
            .collect();
        if all.len() >= MIN_SAMPLES {
            return SizeCost {
                usd: median(all),
                basis: "house",
            };
        }
        SizeCost {
            usd: default,
            basis: "defaults",
        }
    };
    Costs(DEFAULT_COSTS.map(|(s, d)| one(s, d)))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Estimate {
    /// What the request has spent plus what its remaining tasks will.
    pub usd: f64,
    pub spent_usd: f64,
    /// project, house or defaults: the weakest source among the sizes used.
    pub basis: String,
    pub week_budget_usd: f64,
    /// The estimate as a share of the week; None while the week has no budget.
    pub week_pct: Option<f64>,
    /// The week used so far by every project.
    pub used_pct: Option<f64>,
    /// What is left under the project's weekly cap.
    pub left_pct: Option<f64>,
    pub fits: bool,
}

/// The estimate for tasks of `sizes` still to do, on top of `spent`, against the week. The remaining part fits
/// when its share of the week is no larger than what is left under the project's cap; a cap of 0 never fits.
pub fn estimate(sizes: &[&str], costs: &Costs, spent: f64, weekly: Option<&WindowUse>) -> Estimate {
    let rank = |b: &str| BASIS.iter().position(|x| *x == b).unwrap_or(0);
    let used: Vec<SizeCost> = if sizes.is_empty() {
        costs.0.to_vec()
    } else {
        sizes.iter().map(|s| costs.of(s)).collect()
    };
    let basis = used
        .iter()
        .map(|c| c.basis)
        .min_by_key(|b| rank(b))
        .unwrap_or("defaults");
    let remaining: f64 = sizes.iter().map(|s| costs.of(s).usd).sum();
    let spent = spent.max(0.0);
    let usd = spent + remaining;
    let (budget, cap, used_pct) = match weekly {
        Some(w) => (w.budget_usd, w.cap_pct, w.used_pct),
        None => (0.0, 100.0, None),
    };
    if budget > 0.0 {
        let used_pct = used_pct.unwrap_or(0.0);
        let left = (cap - used_pct).max(0.0);
        let remaining_pct = remaining / budget * 100.0;
        Estimate {
            usd,
            spent_usd: spent,
            basis: basis.into(),
            week_budget_usd: budget,
            week_pct: Some(usd / budget * 100.0),
            used_pct: Some(used_pct),
            left_pct: Some(left),
            fits: cap > 0.0 && remaining_pct <= left,
        }
    } else {
        Estimate {
            usd,
            spent_usd: spent,
            basis: basis.into(),
            week_budget_usd: 0.0,
            week_pct: None,
            used_pct: None,
            left_pct: None,
            fits: cap > 0.0,
        }
    }
}

/// Whether a plan waits for the owner's go-ahead on its kickoff page before anything is spent.
pub fn needs_kickoff(
    size: &str,
    estimate: &Estimate,
    owner_level: bool,
    manual: bool,
    previous_at_kickoff: bool,
) -> bool {
    size == "project"
        || !estimate.fits
        || estimate.week_pct.is_some_and(|p| p >= KICKOFF_WEEK_PCT)
        || owner_level
        || manual
        || previous_at_kickoff
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db::Window;
    use crate::requests::{NewPoint, NewRequest, fit as fit_request};

    pub(crate) const WORDS: &str =
        "Quiero una web para mi panadería, con tienda, y que mi madre la pueda llevar.";

    pub(crate) fn request() -> RequestView {
        let point = |text: &str, quote: &str, d: &str| NewPoint {
            kind: "must".into(),
            text: text.into(),
            owner_text: text.into(),
            quotes: vec![quote.into()],
            departments: vec![d.into()],
        };
        let new = NewRequest {
            title: "bakery site with a shop".into(),
            owner_title: "Web de la panadería".into(),
            size: "objective".into(),
            language: "es".into(),
            points: vec![
                point(
                    "a site for the bakery",
                    "una web para mi panadería",
                    "engineering",
                ),
                point("an online shop", "con tienda", "engineering"),
                point(
                    "easy to run for a non-technical user",
                    "mi madre la pueda llevar",
                    "uiux",
                ),
            ],
            open: vec![NewPoint {
                kind: "open".into(),
                text: "payment provider".into(),
                owner_text: "con qué se cobra".into(),
                ..Default::default()
            }],
            refers_to: String::new(),
        };
        let keys: Vec<String> = ["engineering", "uiux", "art"].map(String::from).into();
        fit_request(&new, WORDS, &keys).unwrap().view(3)
    }

    pub(crate) fn dept(
        key: &str,
        active: bool,
        source: Source,
        owner: Option<bool>,
    ) -> DepartmentView {
        DepartmentView {
            id: 0,
            key: key.into(),
            area: "create".into(),
            position: 1,
            custom: false,
            name: key.into(),
            head: format!("Head of {key}"),
            portrait: None,
            provisional: false,
            activation: "on_demand".into(),
            specialties: Vec::new(),
            active,
            locked: false,
            source,
            changed_at: None,
            owner,
            rumbo: None,
        }
    }

    pub(crate) fn departments() -> Vec<DepartmentView> {
        [
            "service",
            "direction",
            "product",
            "engineering",
            "uiux",
            "art",
            "content",
            "quality",
            "security",
        ]
        .iter()
        .map(|k| dept(k, false, Source::Default, None))
        .collect()
    }

    fn member(d: &str, points: &[&str]) -> TeamAnswer {
        TeamAnswer {
            department: d.into(),
            why: format!("{d} is needed"),
            owner_why: format!("{d} hace falta"),
            points: points.iter().map(|p| p.to_string()).collect(),
            assignment: format!("{d}: do your part"),
            context: format!("{d} context"),
        }
    }

    fn task(d: &str, title: &str, after: &[i64]) -> TaskAnswer {
        TaskAnswer {
            gives: "The owner sees it".into(),
            value: "high".into(),
            department: d.into(),
            title: title.into(),
            objective: format!("{title}: objective"),
            done_when: "it works".into(),
            size: "normal".into(),
            after: after.to_vec(),
        }
    }

    fn option(label: &str, recommended: bool) -> OptionAnswer {
        OptionAnswer {
            label: label.into(),
            summary: format!("{label} in short"),
            details: format!("{label}: what follows"),
            pros: "fast".into(),
            cons: "less flexible".into(),
            recommended,
        }
    }

    pub(crate) fn answer() -> Answer {
        Answer {
            size: "project".into(),
            types: vec!["web".into(), "software".into(), "web".into()],
            criticality: "high".into(),
            template: "web".into(),
            coordination: "council".into(),
            summary: "A bakery site with a shop, simple to run.".into(),
            owner_summary: "Una web con tienda, fácil de llevar.".into(),
            needs_owner: false,
            team: vec![
                member("uiux", &["R3.3"]),
                member("engineering", &["R3.1", "r3.2", "R9.9"]),
                member("legal", &["R3.1"]),
                member("engineering", &[]),
                member("service", &[]),
            ],
            left_out: vec![LeftOut {
                department: "art".into(),
                why: "the bakery has a logo already".into(),
                owner_why: "ya tenéis logo".into(),
            }],
            tasks: vec![
                task("uiux", "Diseñar la tienda", &[]),
                task("legal", "Revisar el aviso legal", &[]),
                task("engineering", "Montar la tienda", &[1, 2, 5]),
            ],
            decisions: vec![DecisionAnswer {
                title: "Pasarela de pago".into(),
                summary: "Con qué se cobra".into(),
                context: "Si cambia, se rehace el pago.".into(),
                kind: "nonsense".into(),
                recommendation: "La más sencilla".into(),
                options: vec![
                    option("Stripe", false),
                    option("Redsys", true),
                    option("  ", false),
                ],
                about: "open:1".into(),
                basis: "heads".into(),
                owner_level: false,
            }],
            consult: vec![ConsultAsk {
                department: "engineering".into(),
                specialty: "backend".into(),
                question: "Which shop engine fits a small bakery?".into(),
            }],
            rulings: Vec::new(),
        }
    }

    fn ctx<'a>(r: &'a RequestView, d: &'a [DepartmentView], fixed: &'a [String]) -> FitContext<'a> {
        FitContext {
            request: r,
            departments: d,
            exposed: false,
            fixed,
            first_call: true,
            consulted: false,
            council_held: false,
        }
    }

    #[test]
    fn templates_follow_the_vision_and_name_real_departments() {
        let web = template("web").unwrap();
        assert_eq!(
            web.departments,
            [
                "product",
                "uiux",
                "art",
                "content",
                "engineering",
                "quality",
                "security"
            ]
        );
        assert_eq!(web.coordination, "council");
        assert_eq!(template("video").unwrap().coordination, "relay");
        let app = template("app").unwrap();
        assert!(app.departments.contains(&"operations") && app.departments.contains(&"analytics"));
        assert_eq!(
            template("software").unwrap().departments,
            ["engineering", "docs", "quality", "security"]
        );
        assert!(
            template("game")
                .unwrap()
                .departments
                .starts_with(&["gamedesign"])
        );
        let house = [
            "product",
            "engineering",
            "uiux",
            "research",
            "art",
            "audiovisual",
            "gamedesign",
            "content",
            "docs",
            "quality",
            "security",
            "improvement",
            "operations",
            "analytics",
        ];
        for t in TEMPLATES {
            assert!(t.departments.iter().all(|d| house.contains(d)), "{}", t.key);
        }
        assert_eq!(
            template_line(template("video").unwrap()),
            "video: audiovisual, content, quality; relay"
        );
    }

    #[test]
    fn fit_keeps_the_classification_team_and_tasks_that_hold() {
        let r = request();
        let d = departments();
        let p = fit(&answer(), &ctx(&r, &d, &[])).unwrap();
        assert_eq!(
            (p.size.as_str(), p.criticality.as_str()),
            ("project", "high")
        );
        assert_eq!(p.types, ["web", "software"]);
        assert_eq!(
            (p.template.as_str(), p.coordination.as_str()),
            ("web", "council")
        );
        let convened: Vec<&str> = p.convened().map(|m| m.department.as_str()).collect();
        assert_eq!(
            convened,
            ["uiux", "engineering"],
            "relay order kept, duplicates and unknown keys dropped"
        );
        let eng = p.member("engineering").unwrap();
        assert_eq!(eng.points, ["R3.1", "R3.2"], "unknown point codes dropped");
        assert!(eng.from_template);
        assert_eq!(eng.context, "engineering context");
        let art = p.member("art").unwrap();
        assert_eq!(
            (art.state.as_str(), art.owner_why.as_str()),
            ("left_out", "ya tenéis logo")
        );
        for k in ["product", "content", "quality", "security"] {
            let m = p.member(k).unwrap();
            assert_eq!(
                (m.state.as_str(), m.from_template),
                ("left_out", true),
                "{k}"
            );
            assert_eq!(m.owner_why, "No hace falta para este encargo.");
        }
        assert!(p.member("service").is_none() && p.member("legal").is_none());
        assert!(p.uncovered.is_empty());
        // The legal task went with its department: the shop now waits for the design only.
        assert_eq!(p.tasks.len(), 2);
        assert_eq!(p.tasks[1].after, [1]);
        // The decision: blank options dropped, the recommended first, kind and basis made valid.
        let b = &p.decisions[0];
        assert_eq!(
            b.decision
                .options
                .iter()
                .map(|o| (o.label.as_str(), o.recommended))
                .collect::<Vec<_>>(),
            [("Redsys", true), ("Stripe", false)]
        );
        assert_eq!(b.decision.kind, "process");
        assert_eq!(b.decision.basis, "alone", "no council was held");
        assert_eq!(
            (b.decision.purpose.as_str(), b.decision.asked_by.as_str()),
            ("behalf", "direction")
        );
        assert_eq!(b.about, "open:1");
        assert!(
            p.unsettled.is_empty(),
            "the open item is settled by the decision"
        );
        assert_eq!(p.consult.len(), 1);
        assert_eq!(p.owner_summary, "Una web con tienda, fácil de llevar.");
    }

    #[test]
    fn bad_values_fall_back_and_the_owners_switches_win() {
        let r = request();
        let mut d = departments();
        // The owner switched Art on for this request and UI/UX off.
        for x in &mut d {
            if x.key == "art" {
                (x.active, x.source, x.owner) = (true, Source::Owner, Some(true));
            }
            if x.key == "uiux" {
                (x.active, x.source, x.owner) = (false, Source::Owner, Some(false));
            }
        }
        let mut a = answer();
        a.size = "huge".into();
        a.types = vec!["poetry".into()];
        a.criticality = "".into();
        a.template = "spaceship".into();
        a.coordination = "".into();
        a.left_out.clear();
        a.decisions[0].about = "open:7".into();
        let p = fit(
            &a,
            &FitContext {
                exposed: true,
                first_call: false,
                ..ctx(&r, &d, &[])
            },
        )
        .unwrap();
        assert_eq!(
            (
                p.size.as_str(),
                p.types.clone(),
                p.criticality.as_str(),
                p.template.as_str(),
                p.coordination.as_str()
            ),
            (
                "improvement",
                vec!["software".to_owned()],
                "normal",
                "",
                "relay"
            )
        );
        let ui = p.member("uiux").unwrap();
        assert_eq!(
            (ui.state.as_str(), ui.why.as_str()),
            ("unavailable", "uiux is needed"),
            "keeps Rumbo's reason"
        );
        assert_eq!(
            p.member("art").unwrap().state,
            "convened",
            "asked for by the owner"
        );
        let sec = p.member("security").unwrap();
        assert_eq!(
            sec.state, "convened",
            "a published project always has Security"
        );
        assert!(sec.owner_why.starts_with("El proyecto es público"));
        assert_eq!(
            p.uncovered,
            ["R3.3"],
            "only UI/UX covered it, and it is off"
        );
        assert_eq!(p.tasks.len(), 1, "the UI/UX task went with it");
        assert!(p.tasks[0].after.is_empty());
        assert_eq!(p.decisions[0].about, "other");
        assert_eq!(p.unsettled, ["payment provider"]);
        assert!(
            p.consult.is_empty(),
            "only the first call may ask a specialist"
        );
    }

    #[test]
    fn fixed_choices_are_not_recorded_again_and_bases_are_what_happened() {
        let r = request();
        let d = departments();
        let fixed = vec!["  pasarela  de PAGO ".to_owned()];
        let p = fit(&answer(), &ctx(&r, &d, &fixed)).unwrap();
        assert!(p.decisions.is_empty());
        assert_eq!(p.unsettled, ["payment provider"]);
        let mut a = answer();
        a.decisions[0].basis = "specialist".into();
        a.decisions[0].owner_level = true;
        let p = fit(
            &a,
            &FitContext {
                consulted: true,
                ..ctx(&r, &d, &[])
            },
        )
        .unwrap();
        assert_eq!(p.decisions[0].decision.basis, "specialist");
        assert!(p.owner_level());
        let mut a = answer();
        a.decisions[0].basis = "heads".into();
        let p = fit(
            &a,
            &FitContext {
                council_held: true,
                ..ctx(&r, &d, &[])
            },
        )
        .unwrap();
        assert_eq!(p.decisions[0].decision.basis, "heads");
        // A decision with one usable option is no decision.
        let mut a = answer();
        a.decisions[0].options.truncate(1);
        assert!(fit(&a, &ctx(&r, &d, &[])).unwrap().decisions.is_empty());
    }

    #[test]
    fn an_answer_without_team_task_or_summary_is_unusable() {
        let r = request();
        let d = departments();
        let mut a = answer();
        a.team = vec![member("legal", &[])];
        assert_eq!(fit(&a, &ctx(&r, &d, &[])), Err(Unusable::NoTeam));
        let mut a = answer();
        a.tasks = vec![task("legal", "x", &[])];
        assert_eq!(fit(&a, &ctx(&r, &d, &[])), Err(Unusable::NoTask));
        let mut a = answer();
        a.summary = "  ".into();
        assert_eq!(fit(&a, &ctx(&r, &d, &[])), Err(Unusable::NoSummary));
        assert_eq!(
            fit(&Answer::default(), &ctx(&r, &d, &[])),
            Err(Unusable::NoTeam)
        );
    }

    #[test]
    fn a_task_carries_what_direction_told_its_head() {
        let r = request();
        let d = departments();
        let p = fit(&answer(), &ctx(&r, &d, &[])).unwrap();
        let tasks = new_tasks(&p, &r);
        let o = &tasks[1].objective;
        assert!(
            o.starts_with(
                "Montar la tienda: objective\n\nFrom Project direction (R-3, engineering):"
            ),
            "{o}"
        );
        assert!(o.contains("\nAssignment: engineering: do your part"));
        assert!(o.contains("\nContext: engineering context"));
        assert!(o.contains("\n- R3.1 a site for the bakery\n- R3.2 an online shop"));
        assert_eq!(tasks[1].after_new, [1]);
        assert_eq!(tasks[1].department, "engineering");
    }

    #[test]
    fn the_fallback_files_the_whole_request_as_one_task() {
        let r = request();
        let p = fallback(&r, &departments());
        assert_eq!(p.tasks.len(), 1);
        assert_eq!(p.tasks[0].department, "engineering");
        assert_eq!(p.tasks[0].title, "Web de la panadería");
        assert!(p.tasks[0].objective.contains(WORDS));
        assert_eq!(
            p.member("engineering").unwrap().points,
            ["R3.1", "R3.2", "R3.3"]
        );
    }

    fn week(budget: f64, used_pct: f64, cap: f64) -> WindowUse {
        WindowUse {
            window: Window::Weekly,
            budget_usd: budget,
            used_usd: budget * used_pct / 100.0,
            resets_at: None,
            used_pct: (budget > 0.0).then_some(used_pct),
            cap_pct: cap,
            over: None,
            project_usd: 0.0,
            project_paid_usd: 0.0,
        }
    }

    #[test]
    fn medians_need_three_samples_or_fall_back() {
        let s = |own: bool, size: &str, c: f64| (own, size.to_owned(), c);
        let none = median_costs(&[]);
        assert_eq!(
            none.of("normal"),
            SizeCost {
                usd: 3.0,
                basis: "defaults"
            }
        );
        let house = median_costs(&[
            s(false, "normal", 1.0),
            s(false, "normal", 2.0),
            s(true, "normal", 10.0),
        ]);
        assert_eq!(
            house.of("normal"),
            SizeCost {
                usd: 2.0,
                basis: "house"
            }
        );
        let own = median_costs(&[
            s(true, "normal", 1.0),
            s(true, "normal", 2.0),
            s(true, "normal", 4.0),
            s(true, "normal", 5.0),
            s(false, "normal", 100.0),
        ]);
        assert_eq!(
            own.of("normal"),
            SizeCost {
                usd: 3.0,
                basis: "project"
            }
        );
        assert_eq!(own.of("large").basis, "defaults");
        // The estimate's basis is the weakest of the sizes it uses.
        assert_eq!(estimate(&["normal"], &own, 0.0, None).basis, "project");
        assert_eq!(
            estimate(&["normal", "small"], &own, 0.0, None).basis,
            "defaults"
        );
        assert_eq!(estimate(&["normal"], &house, 0.0, None).basis, "house");
    }

    #[test]
    fn the_estimate_is_a_share_of_the_week_and_fits_under_the_cap() {
        let costs = median_costs(&[]);
        let e = estimate(
            &["normal", "normal"],
            &costs,
            1.0,
            Some(&week(100.0, 50.0, 80.0)),
        );
        assert_eq!(e.usd, 7.0);
        assert!(e.week_pct.is_some_and(|p| (p - 7.0).abs() < 1e-9));
        assert!(e.left_pct.is_some_and(|p| (p - 30.0).abs() < 1e-9));
        assert!(e.fits);
        // 6 % still to spend, 5 % left under the cap: it does not fit.
        let e = estimate(
            &["normal", "normal"],
            &costs,
            0.0,
            Some(&week(100.0, 75.0, 80.0)),
        );
        assert!(!e.fits);
        // Not measured: it fits unless the cap is 0.
        let e = estimate(&["large"], &costs, 0.0, Some(&week(0.0, 0.0, 100.0)));
        assert_eq!((e.week_pct, e.fits), (None, true));
        assert!(!estimate(&["small"], &costs, 0.0, Some(&week(0.0, 0.0, 0.0))).fits);
        assert!(!estimate(&["small"], &costs, 0.0, Some(&week(100.0, 0.0, 0.0))).fits);
    }

    #[test]
    fn big_or_costly_or_owner_level_plans_wait_for_the_go_ahead() {
        let fits = Estimate {
            fits: true,
            week_pct: Some(2.0),
            ..Default::default()
        };
        assert!(!needs_kickoff("improvement", &fits, false, false, false));
        assert!(needs_kickoff("project", &fits, false, false, false));
        assert!(needs_kickoff(
            "improvement",
            &Estimate {
                fits: false,
                ..fits.clone()
            },
            false,
            false,
            false
        ));
        assert!(needs_kickoff(
            "script",
            &Estimate {
                week_pct: Some(10.0),
                ..fits.clone()
            },
            false,
            false,
            false
        ));
        assert!(needs_kickoff("script", &fits, true, false, false));
        assert!(needs_kickoff("script", &fits, false, true, false));
        assert!(needs_kickoff("script", &fits, false, false, true));
    }
}
