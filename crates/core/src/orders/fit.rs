//! A head's work orders as pure rules: the vocabulary, the check of every field against the departments data and
//! the model registry, the order the code writes when the head gives none it can use, and the piece's plan text.
//! The head proposes; this code decides what is kept, and says what it changed in the order's note.

use serde::{Deserialize, Serialize};

use crate::departments::DepartmentView;
use crate::phase::Phase;
use crate::pipeline::{MAX_ROUNDS, setting};
use crate::providers::{self, Cost, Location};
use crate::settings::Effective;
use crate::specialties::Kind;
use crate::vigia::{self, Veto};
use crate::work::{NewDecision, Task};

/// How the starlings of an order work together.
pub const FORMATIONS: &[&str] = &["solo", "parallel", "chorus", "debate", "relay"];
/// The formations a head is offered; any other becomes solo.
pub const RUNNABLE_FORMATIONS: &[&str] = FORMATIONS;
/// What an order delivers: a change to the project, or a text other orders and heads build on.
pub const DELIVERS: &[&str] = &["change", "report"];
pub const SIZES: &[&str] = &["small", "normal", "large"];
pub const MAX_ORDERS: usize = 12;
pub const MAX_STARLINGS: i64 = 4;
/// The turns each side of a debate takes: a blind proposal, then one rebuttal. Never a third (`order_members.turns`
/// checks it too).
pub const DEBATE_TURNS: i64 = 2;
pub const MAX_SONGS: usize = 5;
pub const MAX_FILES: usize = 30;
pub const MAX_SETTLED: usize = 10;

pub(crate) const TITLE_CHARS: usize = 120;
const WHAT_CHARS: usize = 4000;
pub(crate) const DONE_CHARS: usize = 2000;
const WHY_CHARS: usize = 1000;
const FILE_CHARS: usize = 300;
const SUMMARY_CHARS: usize = 1500;
const LINE_CHARS: usize = 300;
const PART_CHARS: usize = 4000;
const POSITION_CHARS: usize = 1500;
const LEG_CHARS: usize = 1500;
/// The most specialties one head answer may create, and the most of them one order may list.
pub const MAX_NEW_SPECIALTIES: usize = 2;
pub const MAX_MADE_TO_MEASURE: usize = 2;
const SPECIALTY_NAME_CHARS: usize = 80;
const SPECIALTY_WHAT_CHARS: usize = 600;

/// One part of a parallel order as the head wrote it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct PartAnswer {
    pub title: String,
    pub what: String,
    pub files: Vec<String>,
}

/// One order as the head wrote it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct OrderAnswer {
    pub title: String,
    pub specialty: String,
    pub starlings: i64,
    pub formation: String,
    pub rounds: i64,
    pub model: String,
    pub effort: String,
    pub location: String,
    pub unrestricted: bool,
    pub songs: Vec<String>,
    pub what: String,
    pub done_when: String,
    pub files: Vec<String>,
    pub why: String,
    pub delivers: String,
    pub size: String,
    /// The positions (1 is the first) of earlier orders of the same list whose delivery this one needs.
    pub after: Vec<i64>,
    /// Parallel: one part per starling.
    pub parts: Vec<PartAnswer>,
    /// One model ref per starling; the first is `model`.
    pub models: Vec<String>,
    /// Debate: the two approaches its starlings argue.
    pub positions: Vec<String>,
    /// Relay: what each leg does, optional.
    pub legs: Vec<String>,
    /// The names of the answer's new specialties this order uses.
    pub made_to_measure: Vec<String>,
}

/// A specialty the head creates for its piece, as it wrote it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct NewSpecialtyAnswer {
    pub name: String,
    /// `starling` or `song`.
    pub kind: String,
    pub what: String,
    /// Song refs it carries.
    pub songs: Vec<String>,
}

/// A checked new specialty, ready to be stored with the orders.
#[derive(Debug, Clone, PartialEq)]
pub struct MadeToMeasure {
    pub name: String,
    pub kind: Kind,
    pub what: String,
    pub songs: Vec<String>,
}

/// The head's whole answer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct HeadAnswer {
    pub summary: String,
    /// The choices it settled itself, one line each.
    pub settled: Vec<String>,
    pub needs_user: String,
    /// The question for the owner, read apart from the rest so a malformed one never loses the orders.
    #[serde(skip)]
    pub question: Option<NewDecision>,
    pub orders: Vec<OrderAnswer>,
    /// The work it asks other departments for.
    pub asks: Vec<Ask>,
    /// Specialties it creates for this piece when none of its department's fits.
    pub new_specialties: Vec<NewSpecialtyAnswer>,
}

/// A request for work the head makes of another department, as the head wrote it and as it is kept.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Ask {
    /// The key of the department asked.
    pub to: String,
    pub title: String,
    pub what: String,
    pub done_when: String,
    /// `report` or `change`.
    pub delivers: String,
}

/// A checked work order, ready to be stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Order {
    /// 1 is the first of its batch.
    pub position: i64,
    pub title: String,
    pub specialty: String,
    pub starlings: i64,
    pub formation: String,
    pub rounds: i64,
    pub model: String,
    pub effort: String,
    /// local or remote.
    pub location: String,
    pub unrestricted: bool,
    /// Song refs, `<department>.<specialty>`.
    pub songs: Vec<String>,
    pub what: String,
    pub done_when: String,
    pub files: Vec<String>,
    pub why: String,
    pub delivers: String,
    pub size: String,
    /// Positions of earlier orders of the batch.
    pub after: Vec<i64>,
    /// Parallel: one part per starling.
    pub parts: Vec<Part>,
    /// One model ref per starling; the first is `model`.
    pub models: Vec<String>,
    /// Debate: exactly two approaches.
    pub positions: Vec<String>,
    /// Relay: at most one text per leg.
    pub legs: Vec<String>,
    /// The name of the new starling specialty the order is assigned to, in place of `specialty`; the store gives
    /// the order its key.
    pub made_specialty: Option<String>,
    /// The names of the new song specialties the order carries.
    pub made_songs: Vec<String>,
    /// What the order is judged against: its done_when as it was written.
    pub bar: String,
    /// What the code changed in the head's order, one sentence each, joined by «; ».
    pub note: String,
}

/// One checked part of a parallel order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub title: String,
    pub what: String,
    pub files: Vec<String>,
}

/// A model a head may give an order: from the registry (those with tools), or the configured starling model.
#[derive(Debug, Clone, PartialEq)]
pub struct Offered {
    pub model_ref: String,
    pub label: String,
    pub location: Location,
    pub restricted: bool,
    pub tier: u8,
    /// plan, free or metered.
    pub cost: &'static str,
}

impl Offered {
    pub fn location_key(&self) -> &'static str {
        match self.location {
            Location::Local => "local",
            Location::Remote => "remote",
        }
    }

    /// One line about it for the head's message.
    pub fn line(&self) -> String {
        format!(
            "{}: {}, {}, {}, tier {} of 5, cost {}",
            self.model_ref,
            self.label,
            self.location_key(),
            if self.restricted {
                "restricted"
            } else {
                "unrestricted"
            },
            self.tier,
            self.cost
        )
    }
}

/// The models a head may choose from: every registry model that works with tools (Claude's and the local ones), plus
/// the configured starling model when it is a full Claude id the registry does not list (remote, restricted, the most
/// capable tier). `outside_plan` are the models the owner's plan does not include (`models.outside_plan`): they are
/// never offered, so no order lands on one, not even the most capable model an order falls back to. The configured
/// starling model is the owner's explicit choice and stays.
pub fn offered_models(starling_model: &str, outside_plan: &[String]) -> Vec<Offered> {
    let mut out: Vec<Offered> = providers::MODELS
        .iter()
        .filter(|m| m.tools)
        .filter(|m| {
            m.model_ref == starling_model.trim() || !outside_plan.iter().any(|x| x == m.model_ref)
        })
        .map(|m| Offered {
            model_ref: m.model_ref.to_owned(),
            label: m.label.to_owned(),
            location: m.location,
            restricted: m.restricted,
            tier: m.tier,
            cost: match m.cost {
                Cost::Plan => "plan",
                Cost::Free => "free",
                Cost::Metered { .. } => "metered",
            },
        })
        .collect();
    let r = starling_model.trim();
    if let Some((p, None)) = providers::resolve(r)
        && p.id == "claude"
        && !out.iter().any(|o| o.model_ref == r)
    {
        out.push(Offered {
            model_ref: r.to_owned(),
            label: r.to_owned(),
            location: Location::Remote,
            restricted: true,
            tier: 5,
            cost: "plan",
        });
    }
    out
}

/// The models on offer under the project's settings: `starling.model` and `models.outside_plan`, without the
/// models the effective `vigia.vetoes` veto.
pub fn offered_for(eff: &[Effective]) -> Vec<Offered> {
    let starling = setting(eff, "starling.model")
        .as_str()
        .unwrap_or("sonnet")
        .to_owned();
    let outside: Vec<String> = setting(eff, "models.outside_plan")
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let vetoes = vigia::vetoes(&setting(eff, "vigia.vetoes"));
    let mut offered = offered_models(&starling, &outside);
    offered.retain(|m| !vigia::model_vetoed(&m.model_ref, &vetoes));
    offered
}

/// What the orders are checked against.
#[derive(Debug, Clone, Copy)]
pub struct FitContext<'a> {
    /// The head's own department.
    pub department: &'a DepartmentView,
    /// The songs the head may pick: the library's pickable ones for the project.
    pub songs: &'a [crate::songs::Resolved],
    pub models: &'a [Offered],
    /// The owner's effective vetoes: a vetoed model is never given to an order, whatever `models` holds.
    pub vetoes: &'a [Veto],
    /// The starling model and effort settings: what the code's own order uses.
    pub fallback_model: &'a str,
    pub fallback_effort: &'a str,
    /// A prototype has fewer orders, and each starts on the owner's default model.
    pub phase: Phase,
    pub piece_size: &'a str,
    /// The keys of the departments the head may ask: the other ones of the project that are on.
    pub askable: &'a [String],
    /// The departments up the chain of asks that created this piece, nearest first; empty when the owner's request
    /// created it.
    pub ask_chain: &'a [String],
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].trim_end().to_owned(),
        None => s.to_owned(),
    }
}

pub(crate) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A project path a starling may be pointed at: relative, inside the project, not empty.
pub(crate) fn clean_file(f: &str) -> Option<String> {
    let f = f.trim().replace('\\', "/");
    let drive = f.chars().nth(1) == Some(':');
    let climbs = f.split('/').any(|part| part == "..");
    (!f.is_empty() && !f.starts_with('/') && !drive && !climbs && f.chars().count() <= FILE_CHARS)
        .then_some(f)
}

/// The location a model runs in, when the ref is known.
pub(crate) fn location_of(models: &[Offered], r: &str) -> Option<&'static str> {
    if let Some(m) = models.iter().find(|m| m.model_ref == r) {
        return Some(m.location_key());
    }
    match providers::resolve(r) {
        Some((p, _)) => Some(match p.location {
            Location::Local => "local",
            Location::Remote => "remote",
        }),
        None => None,
    }
}

/// The model an order gets: the head's when it runs where the order says and, for an unrestricted order, accepts
/// everything; otherwise the most capable that does. None when no offered model does.
fn pick_model<'m>(
    models: &'m [Offered],
    wanted: &str,
    location: &str,
    unrestricted: bool,
) -> Option<&'m Offered> {
    let fits = |m: &&Offered| m.location_key() == location && (!unrestricted || !m.restricted);
    if let Some(m) = models
        .iter()
        .find(|m| m.model_ref == wanted.trim())
        .filter(fits)
    {
        return Some(m);
    }
    models.iter().filter(fits).max_by_key(|m| m.tier)
}

/// The offered models the owner's vetoes leave.
fn allowed(ctx: &FitContext) -> Vec<Offered> {
    ctx.models
        .iter()
        .filter(|m| !vigia::model_vetoed(&m.model_ref, ctx.vetoes))
        .cloned()
        .collect()
}

/// Say, in `note`, that the owner vetoes `wanted`, when it does.
fn vetoed(wanted: &str, vetoes: &[Veto], note: &mut Vec<String>) -> bool {
    let is = vigia::model_vetoed(wanted.trim(), vetoes);
    if is {
        note.push(format!(
            "model {} is vetoed by the owner: replaced",
            one_line(wanted)
        ));
    }
    is
}

/// The models that may stand in for `main` in another seat: offered where the order runs, and refusing the same work
/// it does (restricted or not). The nearest tier first, then the more capable, then registry order.
fn same_kind_models<'m>(models: &'m [Offered], main: &Offered, location: &str) -> Vec<&'m Offered> {
    let mut out: Vec<&Offered> = models
        .iter()
        .filter(|m| m.location_key() == location && m.restricted == main.restricted)
        .collect();
    out.sort_by_key(|m| (m.tier.abs_diff(main.tier), std::cmp::Reverse(m.tier)));
    out
}

/// Project paths, cleaned: inside the project, without repeats, at most [`MAX_FILES`].
fn clean_files(asked: &[String], note: &mut Vec<String>) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for f in asked {
        match clean_file(f) {
            Some(f) if files.len() < MAX_FILES => {
                if !files.contains(&f) {
                    files.push(f);
                }
            }
            Some(_) => {}
            None if f.trim().is_empty() => {}
            None => note.push(format!(
                "file «{}» is not a path inside the project: dropped",
                one_line(f)
            )),
        }
    }
    if asked.len() > MAX_FILES {
        note.push(format!("more than {MAX_FILES} files: the rest dropped"));
    }
    files
}

/// The parts of a parallel order: those with something to do, at most one per starling, each clipped.
fn clean_parts(asked: &[PartAnswer], note: &mut Vec<String>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for (i, p) in asked.iter().enumerate() {
        let what = clip(&p.what, PART_CHARS);
        if what.is_empty() {
            note.push(format!("part {} says nothing to do: dropped", i + 1));
            continue;
        }
        if parts.len() as i64 >= MAX_STARLINGS {
            note.push(format!("more than {MAX_STARLINGS} parts: the rest dropped"));
            break;
        }
        let mut title = clip(&one_line(&p.title), TITLE_CHARS);
        if title.is_empty() {
            title = clip(&one_line(&what), TITLE_CHARS);
        }
        let files = clean_files(&p.files, note);
        parts.push(Part { title, what, files });
    }
    let mut shared: Vec<&str> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        for f in &p.files {
            if !shared.contains(&f.as_str()) && parts[i + 1..].iter().any(|q| q.files.contains(f)) {
                shared.push(f);
                note.push(format!("file {f} is in more than one part"));
            }
        }
    }
    parts
}

/// The shape of an order once its formation's needs are checked.
struct Crew {
    formation: String,
    starlings: i64,
    parts: Vec<Part>,
    positions: Vec<String>,
    legs: Vec<String>,
}

/// How many starlings the formation takes and what each needs. A parallel order without two usable parts, or a
/// debate without exactly two positions, becomes solo.
fn crew(o: &OrderAnswer, formation: &str, note: &mut Vec<String>) -> Crew {
    let solo = || Crew {
        formation: "solo".into(),
        starlings: 1,
        parts: Vec::new(),
        positions: Vec::new(),
        legs: Vec::new(),
    };
    let mut c = Crew {
        formation: formation.to_owned(),
        ..solo()
    };
    match formation {
        "parallel" => {
            let parts = clean_parts(&o.parts, note);
            if parts.len() < 2 {
                note.push(format!("parallel needs 2 to {MAX_STARLINGS} parts: solo"));
                return solo();
            }
            c.starlings = parts.len() as i64;
            c.parts = parts;
        }
        "debate" => {
            let positions: Vec<String> = o
                .positions
                .iter()
                .map(|p| clip(p, POSITION_CHARS))
                .filter(|p| !p.is_empty())
                .collect();
            if positions.len() != 2 {
                note.push("debate needs exactly 2 positions: solo".to_owned());
                return solo();
            }
            c.starlings = 2;
            c.positions = positions;
        }
        "chorus" | "relay" => {
            c.starlings = o.starlings.clamp(2, MAX_STARLINGS);
            if formation == "relay" {
                let mut legs: Vec<String> = o.legs.iter().map(|l| clip(l, LEG_CHARS)).collect();
                if legs.len() as i64 > c.starlings {
                    note.push(format!(
                        "{} legs for {} starlings: the rest dropped",
                        legs.len(),
                        c.starlings
                    ));
                    legs.truncate(c.starlings as usize);
                }
                while legs.last().is_some_and(String::is_empty) {
                    legs.pop();
                }
                c.legs = legs;
            }
        }
        _ => {}
    }
    if o.starlings != 0 && o.starlings != c.starlings {
        note.push(format!(
            "{} starlings do not fit {formation}: {}",
            o.starlings, c.starlings
        ));
    }
    c
}

/// One model per starling, the first the order's own. A model the head lists must run where the order runs and
/// refuse the same work the order's model does, or it is replaced. A chorus fills its other seats with distinct
/// models of the same kind while there are any; every other formation fills them with the order's model.
fn crew_models(
    o: &OrderAnswer,
    c: &Crew,
    main: &Offered,
    models: &[Offered],
    vetoes: &[Veto],
    location: &str,
    note: &mut Vec<String>,
) -> Vec<String> {
    let kind = if o.unrestricted { " unrestricted" } else { "" };
    let chorus = c.formation == "chorus";
    let mut out = vec![main.model_ref.clone()];
    if let Some(first) = o.models.first().map(|m| m.trim())
        && !first.is_empty()
        && first != main.model_ref
        && first != o.model.trim()
    {
        note.push(format!(
            "the first model «{}» is not the order's: {}",
            one_line(first),
            main.model_ref
        ));
    }
    if o.models.len() as i64 > c.starlings {
        note.push(format!(
            "{} models for {} starling{}: the rest dropped",
            o.models.len(),
            c.starlings,
            if c.starlings == 1 { "" } else { "s" }
        ));
    }
    let mut short = false;
    for seat in 1..c.starlings as usize {
        let wanted = o
            .models
            .get(seat)
            .map(|m| m.trim())
            .filter(|m| !m.is_empty());
        let asked = wanted.and_then(|w| {
            if vetoed(w, vetoes, note) {
                return None;
            }
            let m = pick_model(models, w, location, o.unrestricted)?;
            if m.model_ref != w {
                note.push(format!(
                    "model «{}» does not fit a {location}{kind} order: {}",
                    one_line(w),
                    m.model_ref
                ));
            }
            if m.restricted != main.restricted {
                note.push(format!(
                    "model {} does not refuse the same work as {}: replaced",
                    m.model_ref, main.model_ref
                ));
                return None;
            }
            if chorus && out.contains(&m.model_ref) {
                note.push(format!(
                    "model {} is already in the chorus: replaced",
                    m.model_ref
                ));
                return None;
            }
            Some(m.model_ref.clone())
        });
        let chosen = asked.unwrap_or_else(|| {
            if !chorus {
                return main.model_ref.clone();
            }
            match same_kind_models(models, main, location)
                .into_iter()
                .find(|m| !out.contains(&m.model_ref))
            {
                Some(m) => m.model_ref.clone(),
                None => {
                    short = true;
                    main.model_ref.clone()
                }
            }
        });
        out.push(chosen);
    }
    if short {
        let mut distinct = out.clone();
        distinct.sort();
        distinct.dedup();
        note.push(format!(
            "only {} distinct model{} on offer",
            distinct.len(),
            if distinct.len() == 1 { "" } else { "s" }
        ));
    }
    out
}

/// The most asks one answer may make.
pub const MAX_ASKS: usize = 3;
/// How long a chain of asks may grow: a piece that already sits two asks deep asks nobody.
pub const MAX_ASK_DEPTH: usize = 2;
/// How many rounds of asks one piece's head may make: from the next round on, its asks are dropped.
pub const MAX_ASK_ROUNDS: i64 = 2;

/// Check the head's asks. The asks kept, each with a title and a `delivers` that fit, and a note for each one dropped.
/// An ask is dropped when it goes to the head's own department, to one that is unknown or off, to one up the chain
/// of asks that created this piece, or when it says nothing to do or is past the limit; all of them are dropped when
/// the chain is already at its depth.
pub fn fit_asks(a: &HeadAnswer, ctx: &FitContext) -> (Vec<Ask>, Vec<String>) {
    let mut kept: Vec<Ask> = Vec::new();
    let mut notes = Vec::new();
    if a.asks.is_empty() {
        return (kept, notes);
    }
    if ctx.ask_chain.len() >= MAX_ASK_DEPTH {
        notes.push(format!(
            "this piece is already {MAX_ASK_DEPTH} asks deep: every ask dropped"
        ));
        return (kept, notes);
    }
    for (i, ask) in a.asks.iter().enumerate() {
        let theirs = i + 1;
        let to = ask.to.trim().to_ascii_lowercase();
        let what = clip(&ask.what, WHAT_CHARS);
        if what.is_empty() {
            notes.push(format!("ask {theirs} says nothing to do: dropped"));
        } else if to == ctx.department.key {
            notes.push(format!(
                "ask {theirs} is for the head's own department: dropped"
            ));
        } else if !ctx.askable.contains(&to) {
            notes.push(format!(
                "ask {theirs} is for «{}», which is not a department that is on: dropped",
                one_line(&ask.to)
            ));
        } else if ctx.ask_chain.contains(&to) {
            notes.push(format!(
                "ask {theirs} is for {to}, which already asked up this chain: dropped"
            ));
        } else if kept.len() >= MAX_ASKS {
            notes.push(format!(
                "ask {theirs} is past the limit of {MAX_ASKS} asks: dropped"
            ));
        } else {
            let title = clip(&one_line(&ask.title), TITLE_CHARS);
            let delivers = ask.delivers.trim().to_ascii_lowercase();
            kept.push(Ask {
                to,
                title: if title.is_empty() {
                    clip(&one_line(&what), TITLE_CHARS)
                } else {
                    title
                },
                what,
                done_when: clip(&ask.done_when, DONE_CHARS),
                delivers: if DELIVERS.contains(&delivers.as_str()) {
                    delivers
                } else {
                    "report".to_owned()
                },
            });
        }
    }
    (kept, notes)
}

/// Check the head's new specialties. The ones kept, each with a name, a kind and only songs the head may pick, and a
/// note for each fix: a specialty is dropped when it has no name, repeats an earlier name (whatever the case), has an
/// unknown kind or is past the limit; a song is dropped when it is unknown, repeated or past the limit.
fn fit_specialties(a: &HeadAnswer, ctx: &FitContext) -> (Vec<MadeToMeasure>, Vec<String>) {
    let mut kept: Vec<MadeToMeasure> = Vec::new();
    let mut notes = Vec::new();
    for (i, s) in a.new_specialties.iter().enumerate() {
        let name = clip(&one_line(&s.name), SPECIALTY_NAME_CHARS);
        let kind = Kind::parse(&s.kind.trim().to_ascii_lowercase());
        if name.is_empty() {
            notes.push(format!("new specialty {} has no name: dropped", i + 1));
            continue;
        }
        if kept
            .iter()
            .any(|k| k.name.to_lowercase() == name.to_lowercase())
        {
            notes.push(format!("new specialty «{name}» is a repeat: dropped"));
            continue;
        }
        let Some(kind) = kind else {
            notes.push(format!(
                "new specialty «{name}» has an unknown kind «{}»: dropped",
                one_line(&s.kind)
            ));
            continue;
        };
        if kept.len() >= MAX_NEW_SPECIALTIES {
            notes.push(format!(
                "new specialty «{name}» is past the limit of {MAX_NEW_SPECIALTIES}: dropped"
            ));
            continue;
        }
        let songs = fit_songs(
            &s.songs,
            ctx,
            &mut notes,
            &format!(" of new specialty «{name}»"),
        );
        kept.push(MadeToMeasure {
            name,
            kind,
            what: clip(&s.what, SPECIALTY_WHAT_CHARS),
            songs,
        });
    }
    (kept, notes)
}

/// The song refs of `refs` the head may pick, trimmed, each once and at most [`MAX_SONGS`], with a note for each one
/// dropped; `whose` follows the song in the note (empty for an order's own).
fn fit_songs(
    refs: &[String],
    ctx: &FitContext,
    note: &mut Vec<String>,
    whose: &str,
) -> Vec<String> {
    let mut songs: Vec<String> = Vec::new();
    for r in refs {
        let r = r.trim();
        if !ctx.songs.iter().any(|k| k.reference == r) {
            note.push(format!("song «{}»{whose} is unknown: dropped", one_line(r)));
        } else if !songs.iter().any(|k| k == r) {
            if songs.len() >= MAX_SONGS {
                note.push(format!("more than {MAX_SONGS} songs{whose}: {r} dropped"));
            } else {
                songs.push(r.to_owned());
            }
        }
    }
    songs
}

/// The specialties an order uses, among `made` (the answer's new ones) and `kept` (the department's kept song ones, by
/// name): the first starling one it lists, and the song ones. An unknown name, a repeat, a second starling one or one
/// past the limit is dropped with a note.
fn made_for(
    o: &OrderAnswer,
    made: &[MadeToMeasure],
    kept: &[MadeToMeasure],
    note: &mut Vec<String>,
) -> (Option<String>, Vec<String>) {
    let mut specialty: Option<String> = None;
    let mut songs: Vec<String> = Vec::new();
    for asked in &o.made_to_measure {
        let asked = one_line(asked);
        let Some(m) = made
            .iter()
            .chain(kept)
            .find(|m| m.name.to_lowercase() == asked.to_lowercase())
        else {
            if !asked.is_empty() {
                note.push(format!(
                    "made-to-measure «{asked}» is not a new or kept specialty: dropped"
                ));
            }
            continue;
        };
        if specialty.as_ref() == Some(&m.name) || songs.contains(&m.name) {
            continue;
        }
        if usize::from(specialty.is_some()) + songs.len() >= MAX_MADE_TO_MEASURE {
            note.push(format!(
                "made-to-measure «{}» is past the limit of {MAX_MADE_TO_MEASURE}: dropped",
                m.name
            ));
            continue;
        }
        match m.kind {
            Kind::Starling if specialty.is_some() => note.push(format!(
                "made-to-measure «{}» is a second starling specialty: dropped",
                m.name
            )),
            Kind::Starling => specialty = Some(m.name.clone()),
            Kind::Song => songs.push(m.name.clone()),
        }
    }
    (specialty, songs)
}

/// Whether an answer can go on: it has at least one order or one ask that fit.
pub fn usable(orders: &[Order], asks: &[Ask]) -> bool {
    !orders.is_empty() || !asks.is_empty()
}

/// What the code keeps of a head's answer: its orders, and the new specialties they are stored with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fitted {
    pub orders: Vec<Order>,
    pub specialties: Vec<MadeToMeasure>,
    /// What the code changed in the new specialties, one sentence each.
    pub specialty_notes: Vec<String>,
}

/// Check the head's orders and new specialties. Ok with what is kept, each order with a note of what was changed;
/// Err with the reasons when no order can be used.
pub fn fit(a: &HeadAnswer, ctx: &FitContext) -> Result<Fitted, Vec<String>> {
    let mut reasons = Vec::new();
    let mut kept: Vec<Order> = Vec::new();
    // The head's position of each kept order, to map `after`.
    let mut from: Vec<(i64, i64)> = Vec::new();
    let specialties = crate::departments::assignable(ctx.department);
    let (made, specialty_notes) = fit_specialties(a, ctx);
    let kept_songs: Vec<MadeToMeasure> = crate::departments::kept_songs(ctx.department)
        .into_iter()
        .map(|s| MadeToMeasure {
            name: s.name.clone(),
            kind: Kind::Song,
            what: s.description.clone(),
            songs: Vec::new(),
        })
        .collect();
    let models = allowed(ctx);
    if a.orders.is_empty() {
        reasons.push("the answer has no work orders".to_owned());
    }
    for (i, o) in a.orders.iter().enumerate() {
        let theirs = i as i64 + 1;
        let what = clip(&o.what, WHAT_CHARS);
        if what.is_empty() {
            reasons.push(format!("order {theirs} says nothing to do"));
            continue;
        }
        if kept.len() >= ctx.phase.max_orders() {
            reasons.push(format!(
                "order {theirs} is past the limit of {} orders",
                ctx.phase.max_orders()
            ));
            continue;
        }
        let mut note: Vec<String> = Vec::new();
        let mut title = clip(&one_line(&o.title), TITLE_CHARS);
        if title.is_empty() {
            title = clip(&one_line(&what), TITLE_CHARS);
        }
        // The specialty: a new starling one the order lists, else one of the department's own a starling can have.
        let (made_specialty, made_songs) = made_for(o, &made, &kept_songs, &mut note);
        let specialty = if let Some(made) = &made_specialty {
            note.push(format!(
                "specialty «{}» replaced by the new specialty «{made}»",
                one_line(&o.specialty)
            ));
            // The store writes the new one's key once it has one.
            String::new()
        } else {
            let asked = o.specialty.trim().to_ascii_lowercase();
            match specialties
                .iter()
                .find(|s| s.key == asked || s.name.eq_ignore_ascii_case(o.specialty.trim()))
            {
                Some(s) => s.key.clone(),
                None => {
                    let fallback = specialties
                        .first()
                        .map(|s| s.key.clone())
                        .unwrap_or_else(|| ctx.department.key.clone());
                    note.push(format!(
                        "specialty «{}» is not one of {}'s specialties: {fallback}",
                        one_line(&o.specialty),
                        ctx.department.key
                    ));
                    fallback
                }
            }
        };
        // The formation: only one that runs, with the starlings and the texts it needs.
        let asked = o.formation.trim().to_ascii_lowercase();
        let formation = if RUNNABLE_FORMATIONS.contains(&asked.as_str()) {
            asked
        } else {
            if !asked.is_empty() {
                note.push(format!("formation {asked} is not one that runs: solo"));
            }
            "solo".to_owned()
        };
        let crew = crew(o, &formation, &mut note);
        for (field, given, belongs) in [
            ("parts", !o.parts.is_empty(), "parallel"),
            ("positions", !o.positions.is_empty(), "debate"),
            ("legs", !o.legs.is_empty(), "relay"),
        ] {
            if given && formation != belongs {
                note.push(format!("{field} only fit {belongs}: dropped"));
            }
        }
        let rounds = if o.rounds < 1 {
            MAX_ROUNDS
        } else {
            o.rounds.min(MAX_ROUNDS)
        };
        if o.rounds > MAX_ROUNDS {
            note.push(format!("{} rounds: at most {MAX_ROUNDS}", o.rounds));
        }
        // Where it runs, and a model that runs there and accepts the work.
        let asked = o.location.trim().to_ascii_lowercase();
        let mut location = if asked == "local" || asked == "remote" {
            asked
        } else {
            let derived = location_of(ctx.models, &o.model).unwrap_or("remote");
            if !asked.is_empty() {
                note.push(format!("location «{asked}» is unknown: {derived}"));
            }
            derived.to_owned()
        };
        // No remote model accepts every kind of work: an unrestricted order runs locally.
        if location == "remote"
            && o.unrestricted
            && !models
                .iter()
                .any(|m| m.location_key() == "remote" && !m.restricted)
        {
            note.push("no remote model accepts unrestricted work: moved to local".to_owned());
            location = "local".to_owned();
        }
        let model_vetoed = vetoed(&o.model, ctx.vetoes, &mut note);
        // A prototype starts cheap: only work no remote model accepts, or a local order, keeps the head's choice.
        let starts_cheap = ctx.phase.is_prototype() && !o.unrestricted && location == "remote";
        let wanted = if starts_cheap {
            ctx.fallback_model
        } else {
            o.model.as_str()
        };
        let Some(model) = pick_model(&models, wanted, &location, o.unrestricted) else {
            reasons.push(format!(
                "order {theirs} needs a {location}{} model and there is none",
                if o.unrestricted { " unrestricted" } else { "" }
            ));
            continue;
        };
        if model.model_ref != o.model.trim() && !model_vetoed {
            note.push(format!(
                "model «{}» does not fit a {location}{} order: {}",
                one_line(&o.model),
                if o.unrestricted { " unrestricted" } else { "" },
                model.model_ref
            ));
        }
        let effort = o.effort.trim().to_ascii_lowercase();
        let effort = if crate::settings::EFFORTS.contains(&effort.as_str()) {
            effort
        } else {
            if !effort.is_empty() {
                note.push(format!("effort «{effort}» is unknown: auto"));
            }
            "auto".to_owned()
        };
        let songs = fit_songs(&o.songs, ctx, &mut note, "");
        let seats = crew_models(o, &crew, model, &models, ctx.vetoes, &location, &mut note);
        let files = clean_files(&o.files, &mut note);
        let asked = o.delivers.trim().to_ascii_lowercase();
        let delivers = if DELIVERS.contains(&asked.as_str()) {
            asked
        } else {
            "change".to_owned()
        };
        let asked = o.size.trim().to_ascii_lowercase();
        let size = if SIZES.contains(&asked.as_str()) {
            asked
        } else if SIZES.contains(&ctx.piece_size) {
            ctx.piece_size.to_owned()
        } else {
            "normal".to_owned()
        };
        let position = kept.len() as i64 + 1;
        let mut after: Vec<i64> = Vec::new();
        for n in &o.after {
            match from.iter().find(|(theirs, _)| theirs == n) {
                Some((_, ours)) if *ours < position => {
                    if !after.contains(ours) {
                        after.push(*ours);
                    }
                }
                _ => note.push(format!("after {n} is not an earlier order: dropped")),
            }
        }
        from.push((theirs, position));
        let done_when = clip(&o.done_when, DONE_CHARS);
        kept.push(Order {
            position,
            title,
            specialty,
            starlings: crew.starlings,
            formation: crew.formation,
            rounds,
            model: model.model_ref.clone(),
            effort,
            location,
            unrestricted: o.unrestricted,
            songs,
            what,
            bar: done_when.clone(),
            done_when,
            files,
            why: clip(&o.why, WHY_CHARS),
            delivers,
            size,
            after,
            parts: crew.parts,
            models: seats,
            positions: crew.positions,
            legs: crew.legs,
            made_specialty,
            made_songs,
            note: note.join("; "),
        });
    }
    if kept.is_empty() {
        Err(reasons)
    } else {
        Ok(Fitted {
            orders: kept,
            specialties: made,
            specialty_notes,
        })
    }
}

/// The piece's own objective, without what Project direction told its head.
pub fn own_objective(piece: &Task) -> &str {
    let o = piece.objective.as_str();
    match o.find(crate::direction::plan::FROM_DIRECTION) {
        Some(i) => o[..i].trim_end(),
        None => o.trim_end(),
    }
}

/// The order the code writes when the head gives none it can use: the whole piece, solo, on the starling settings.
pub fn fallback_order(piece: &Task, ctx: &FitContext) -> Order {
    let specialty = crate::departments::assignable(ctx.department)
        .first()
        .map(|s| s.key.clone())
        .unwrap_or_else(|| ctx.department.key.clone());
    let mut note =
        "the head gave no usable work order: Murmuria wrote one for the whole piece".to_owned();
    let mut model = ctx.fallback_model.trim();
    // The owner's vetoes outrank the settings: a vetoed starling model is replaced by the most capable one left.
    let left = allowed(ctx);
    if vigia::model_vetoed(model, ctx.vetoes)
        && let Some(m) = left.iter().max_by_key(|m| m.tier)
    {
        note.push_str(&format!(
            "; model {model} is vetoed by the owner: {}",
            m.model_ref
        ));
        model = &m.model_ref;
    }
    let location = location_of(ctx.models, model).unwrap_or("remote");
    let effort = if crate::settings::EFFORTS.contains(&ctx.fallback_effort) {
        ctx.fallback_effort
    } else {
        "auto"
    };
    let what = own_objective(piece);
    let model = if model.is_empty() { "sonnet" } else { model }.to_owned();
    let done_when = clip(&piece.done_when, DONE_CHARS);
    Order {
        position: 1,
        title: clip(&one_line(&piece.title), TITLE_CHARS),
        specialty,
        starlings: 1,
        formation: "solo".into(),
        rounds: MAX_ROUNDS,
        models: vec![model.clone()],
        model,
        effort: effort.to_owned(),
        location: location.to_owned(),
        unrestricted: false,
        songs: Vec::new(),
        what: clip(
            if what.is_empty() { &piece.title } else { what },
            WHAT_CHARS,
        ),
        bar: done_when.clone(),
        done_when,
        files: Vec::new(),
        why: String::new(),
        delivers: "change".into(),
        size: if SIZES.contains(&piece.size.as_str()) {
            piece.size.clone()
        } else {
            "normal".into()
        },
        after: Vec::new(),
        parts: Vec::new(),
        positions: Vec::new(),
        legs: Vec::new(),
        made_specialty: None,
        made_songs: Vec::new(),
        note,
    }
}

/// A work order's code: `W-<piece>.<position>`.
pub fn code(piece_id: i64, position: i64) -> String {
    format!("W-{piece_id}.{position}")
}

/// The head's summary, clipped.
pub fn summary(s: &str) -> String {
    clip(s, SUMMARY_CHARS)
}

/// The settled lines, each on one line, clipped, at most [`MAX_SETTLED`].
pub fn settled_lines(v: &[String]) -> Vec<String> {
    v.iter()
        .map(|s| clip(&one_line(s), LINE_CHARS))
        .filter(|s| !s.is_empty())
        .take(MAX_SETTLED)
        .collect()
}

/// The piece's plan as the panel shows it: the summary, what was settled, one line per order, and the new
/// specialties with what the code changed in them. `before` is the last position of the piece's earlier orders,
/// which these go on from; 0 for its first plan.
pub fn render_plan(
    piece_id: i64,
    before: i64,
    summary: &str,
    settled: &[String],
    fitted: &Fitted,
) -> String {
    let mut out = String::new();
    if !summary.trim().is_empty() {
        out.push_str(summary.trim());
        out.push_str("\n\n");
    }
    if !settled.is_empty() {
        out.push_str("Settled:\n");
        for s in settled {
            out.push_str(&format!("- {s}\n"));
        }
        out.push('\n');
    }
    out.push_str("Work orders:\n");
    for o in &fitted.orders {
        let after = if o.after.is_empty() {
            String::new()
        } else {
            format!(
                ", after {}",
                o.after
                    .iter()
                    .map(|n| code(piece_id, before + *n))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        let parts = if o.parts.is_empty() {
            String::new()
        } else {
            format!(", parts {}", o.parts.len())
        };
        let models = if o.models.iter().any(|m| *m != o.model) {
            format!(", models {}", o.models.join(" "))
        } else {
            String::new()
        };
        out.push_str(&format!(
            "- {} {} ({}, {}, {}/{}, {}{parts}{models}{after}): {}\n",
            code(piece_id, before + o.position),
            o.made_specialty.as_deref().unwrap_or(&o.specialty),
            o.delivers,
            o.formation,
            o.model,
            o.effort,
            o.location,
            o.title
        ));
    }
    if !fitted.specialties.is_empty() {
        out.push_str("\nNew specialties:\n");
        for s in &fitted.specialties {
            out.push_str(&format!(
                "- {} ({}): {}\n",
                s.name,
                s.kind.as_str(),
                one_line(&s.what)
            ));
        }
    }
    if !fitted.specialty_notes.is_empty() {
        out.push_str("\nChanged in the new specialties:\n");
        for n in &fitted.specialty_notes {
            out.push_str(&format!("- {n}\n"));
        }
    }
    out.trim_end().to_owned()
}

/// What the head's answer comes to once the mode is applied: in manual mode a head settles nothing, so whatever it
/// would have settled becomes part of its question to the owner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeadCall {
    pub settled: Vec<String>,
    /// The question for the owner, empty when there is none.
    pub ask: String,
    /// What the manual mode moved from settled to the question.
    pub confirm: Vec<String>,
}

pub fn head_call(settled: &[String], needs_user: &str, manual: bool) -> HeadCall {
    let mut call = HeadCall {
        settled: settled_lines(settled),
        ask: needs_user.trim().to_owned(),
        confirm: Vec::new(),
    };
    if manual && !call.settled.is_empty() {
        call.confirm = std::mem::take(&mut call.settled);
        let list = confirm_list(&call.confirm);
        call.ask = if call.ask.is_empty() {
            format!("The project is in manual mode, so these choices are yours to confirm:\n{list}")
        } else {
            format!(
                "{}\n\nAlso yours to confirm (manual mode):\n{list}",
                call.ask
            )
        };
    }
    call
}

pub fn confirm_list(choices: &[String]) -> String {
    choices
        .iter()
        .map(|c| format!("- {c}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::{Source, SpecialtyView};

    /// The default of `models.outside_plan`.
    fn outside() -> Vec<String> {
        vec!["fable".into()]
    }

    fn dept() -> DepartmentView {
        let sp = SpecialtyView::permanent;
        DepartmentView {
            id: 0,
            key: "engineering".into(),
            area: "create".into(),
            position: 1,
            custom: false,
            name: "Engineering".into(),
            head: "Bit".into(),
            portrait: None,
            provisional: false,
            activation: "on_demand".into(),
            specialties: vec![
                sp("architecture", "Architecture and systems"),
                sp("implementation", "Implementation"),
                sp("optimisation", "Optimisation"),
            ],
            active: true,
            locked: false,
            source: Source::Default,
            changed_at: None,
            owner: None,
            rumbo: None,
        }
    }

    /// A pickable song of the global layer.
    fn song(reference: &str, name: &str) -> crate::songs::Resolved {
        crate::songs::Resolved {
            id: 0,
            reference: reference.into(),
            name: name.into(),
            department: "engineering".into(),
            custom: false,
            origin: crate::songs::Author::Seed,
            layer: crate::songs::Layer::Global,
            version: 1,
            body: format!("{name} text."),
            vetoed: None,
        }
    }

    fn songs() -> Vec<crate::songs::Resolved> {
        vec![
            song("engineering.optimisation", "Optimisation"),
            song("engineering.clean_code", "Clean code"),
        ]
    }

    fn order(what: &str) -> OrderAnswer {
        OrderAnswer {
            title: "Do it".into(),
            specialty: "implementation".into(),
            starlings: 1,
            formation: "solo".into(),
            rounds: 2,
            model: "sonnet".into(),
            effort: "medium".into(),
            location: "remote".into(),
            what: what.into(),
            done_when: "tests pass".into(),
            delivers: "change".into(),
            size: "small".into(),
            ..Default::default()
        }
    }

    fn run(orders: Vec<OrderAnswer>, starling: &str) -> Result<Vec<Order>, Vec<String>> {
        run_under(orders, starling, &[])
    }

    fn run_under(
        orders: Vec<OrderAnswer>,
        starling: &str,
        vetoes: &[Veto],
    ) -> Result<Vec<Order>, Vec<String>> {
        let d = dept();
        let s = songs();
        let m = offered_models(starling, &outside());
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes,
            fallback_model: "sonnet",
            fallback_effort: "auto",
            phase: Phase::Product,
            piece_size: "normal",
            askable: &[],
            ask_chain: &[],
        };
        fit(
            &HeadAnswer {
                orders,
                ..Default::default()
            },
            &ctx,
        )
        .map(|f| f.orders)
    }

    fn one(o: OrderAnswer) -> Order {
        run(vec![o], "sonnet").unwrap().remove(0)
    }

    fn ask(to: &str, what: &str) -> Ask {
        Ask {
            to: to.into(),
            title: "A mockup".into(),
            what: what.into(),
            done_when: "A mockup exists".into(),
            delivers: "report".into(),
        }
    }

    fn asked(asks: Vec<Ask>, chain: &[&str]) -> (Vec<Ask>, Vec<String>) {
        let d = dept();
        let s = songs();
        let m = offered_models("sonnet", &outside());
        let askable: Vec<String> = vec!["uiux".into(), "marketing".into()];
        let chain: Vec<String> = chain.iter().map(|k| (*k).to_owned()).collect();
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes: &[],
            fallback_model: "sonnet",
            fallback_effort: "auto",
            phase: Phase::Product,
            piece_size: "normal",
            askable: &askable,
            ask_chain: &chain,
        };
        fit_asks(
            &HeadAnswer {
                asks,
                ..Default::default()
            },
            &ctx,
        )
    }

    #[test]
    fn a_good_ask_is_kept_and_each_wrong_one_is_dropped_with_a_note() {
        let (kept, notes) = asked(vec![ask("uiux", "Draw the screen")], &[]);
        assert_eq!(kept, [ask("uiux", "Draw the screen")]);
        assert!(notes.is_empty(), "{notes:?}");
        // The key is read without case or spaces, and a `delivers` that is no kind becomes a report.
        let mut loose = ask(" UIUX ", "Draw it");
        loose.delivers = "whatever".into();
        let (kept, _) = asked(vec![loose], &[]);
        assert_eq!(
            (kept[0].to.as_str(), kept[0].delivers.as_str()),
            ("uiux", "report")
        );
        for (wrong, why) in [
            (ask("engineering", "Do it"), "own department"),
            (ask("legal", "Do it"), "not a department that is on"),
            (ask("uiux", "   "), "says nothing to do"),
        ] {
            let (kept, notes) = asked(vec![wrong, ask("marketing", "Write the copy")], &[]);
            assert_eq!(kept.len(), 1, "{why}");
            assert_eq!(kept[0].to, "marketing");
            assert!(notes.len() == 1 && notes[0].contains(why), "{notes:?}");
        }
    }

    #[test]
    fn no_more_than_three_asks_are_kept() {
        let four = vec![
            ask("uiux", "One"),
            ask("marketing", "Two"),
            ask("uiux", "Three"),
            ask("marketing", "Four"),
        ];
        let (kept, notes) = asked(four, &[]);
        assert_eq!(kept.len(), MAX_ASKS);
        assert!(
            notes.len() == 1 && notes[0].contains("past the limit"),
            "{notes:?}"
        );
    }

    #[test]
    fn a_department_up_the_chain_is_not_asked_and_a_deep_chain_asks_nobody() {
        let both = vec![ask("uiux", "Back up"), ask("marketing", "Sideways")];
        let (kept, notes) = asked(both.clone(), &["uiux"]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].to, "marketing");
        assert!(notes.len() == 1 && notes[0].contains("already asked up this chain"));
        let (kept, notes) = asked(both, &["uiux", "marketing"]);
        assert!(kept.is_empty());
        assert!(
            notes.len() == 1 && notes[0].contains("every ask dropped"),
            "{notes:?}"
        );
    }

    #[test]
    fn an_answer_is_usable_with_an_order_or_an_ask() {
        let order = one(order("Write the parser"));
        assert!(!usable(&[], &[]));
        assert!(usable(std::slice::from_ref(&order), &[]));
        assert!(usable(&[], &[ask("uiux", "Draw")]));
    }

    #[test]
    fn a_clean_order_is_kept_as_it_is() {
        let o = one(order("Write the parser"));
        assert_eq!(o.position, 1);
        assert_eq!(
            (
                o.specialty.as_str(),
                o.formation.as_str(),
                o.starlings,
                o.rounds
            ),
            ("implementation", "solo", 1, 2)
        );
        assert_eq!(
            (o.model.as_str(), o.effort.as_str(), o.location.as_str()),
            ("sonnet", "medium", "remote")
        );
        assert_eq!((o.delivers.as_str(), o.size.as_str()), ("change", "small"));
        assert!(o.note.is_empty(), "{}", o.note);
    }

    #[test]
    fn an_order_without_anything_to_do_is_dropped() {
        let e = run(vec![order("  ")], "sonnet").unwrap_err();
        assert!(e[0].contains("says nothing to do"), "{e:?}");
        assert!(run(vec![], "sonnet").unwrap_err()[0].contains("no work orders"));
    }

    #[test]
    fn an_empty_title_becomes_a_clip_of_what_to_do() {
        let mut a = order(&"Write the parser for the menu ".repeat(10));
        a.title = " ".into();
        let o = one(a);
        assert!(o.title.starts_with("Write the parser"));
        assert!(o.title.chars().count() <= TITLE_CHARS);
    }

    #[test]
    fn a_specialty_outside_the_department_or_a_song_becomes_its_first_specialty() {
        let mut a = order("x");
        a.specialty = "illustration".into();
        let o = one(a);
        assert_eq!(o.specialty, "architecture");
        assert!(o.note.contains("illustration"), "{}", o.note);
        // A song changes how the work is done; it is never a starling of its own.
        let mut a = order("x");
        a.specialty = "clean_code".into();
        assert_eq!(one(a).specialty, "architecture");
        // A specialty's name works as well as its key.
        let mut a = order("x");
        a.specialty = "Optimisation".into();
        assert_eq!(one(a).specialty, "optimisation");
    }

    #[test]
    fn a_department_without_specialties_uses_its_own_key() {
        let mut d = dept();
        d.specialties.clear();
        let (s, m) = (songs(), offered_models("sonnet", &outside()));
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes: &[],
            fallback_model: "sonnet",
            fallback_effort: "auto",
            phase: Phase::Product,
            piece_size: "normal",
            askable: &[],
            ask_chain: &[],
        };
        let a = HeadAnswer {
            orders: vec![order("x")],
            ..Default::default()
        };
        assert_eq!(fit(&a, &ctx).unwrap().orders[0].specialty, "engineering");
        assert_eq!(
            fallback_order(&Task::default(), &ctx).specialty,
            "engineering"
        );
    }

    #[test]
    fn a_formation_that_does_not_run_becomes_solo_with_one_starling() {
        assert_eq!(RUNNABLE_FORMATIONS, FORMATIONS);
        let mut a = order("x");
        a.formation = "swarm".into();
        a.starlings = 3;
        let o = one(a);
        assert_eq!((o.formation.as_str(), o.starlings), ("solo", 1));
        assert!(o.note.contains("formation swarm"), "{}", o.note);
        assert_eq!(o.models, ["sonnet"]);
        let mut a = order("x");
        a.formation = "SOLO".into();
        a.starlings = 4;
        let o = one(a);
        assert_eq!((o.formation.as_str(), o.starlings), ("solo", 1));
        assert!(o.note.contains("4 starlings"));
    }

    fn formed(formation: &str, starlings: i64) -> OrderAnswer {
        OrderAnswer {
            formation: formation.into(),
            starlings,
            ..order("x")
        }
    }

    fn part(title: &str, what: &str, files: &[&str]) -> PartAnswer {
        PartAnswer {
            title: title.into(),
            what: what.into(),
            files: files.iter().map(|f| f.to_string()).collect(),
        }
    }

    fn positions() -> Vec<String> {
        vec!["Use a table".into(), "Use a tree".into()]
    }

    #[test]
    fn each_formation_clamps_its_starlings_and_notes_it() {
        // (formation, asked, kept)
        for (f, asked, kept) in [
            ("solo", 3, 1),
            ("chorus", 1, 2),
            ("chorus", 9, 4),
            ("chorus", 3, 3),
            ("relay", 1, 2),
            ("relay", 7, 4),
            ("relay", 2, 2),
            ("debate", 3, 2),
            ("debate", 2, 2),
        ] {
            let mut a = formed(f, asked);
            if f == "debate" {
                a.positions = positions();
            }
            let o = one(a);
            assert_eq!(
                (o.formation.as_str(), o.starlings),
                (f, kept),
                "{f} {asked}"
            );
            assert_eq!(o.models.len() as i64, kept, "one model per starling");
            assert_eq!(
                o.note
                    .contains(&format!("{asked} starlings do not fit {f}: {kept}")),
                asked != kept,
                "{f} {asked}: {}",
                o.note
            );
        }
        // No count given: the least the formation takes, without a note.
        for f in ["chorus", "relay"] {
            let o = one(formed(f, 0));
            assert_eq!(o.starlings, 2, "{f}");
            assert!(!o.note.contains("starlings"), "{}", o.note);
        }
    }

    #[test]
    fn a_parallel_order_has_one_cleaned_part_per_starling() {
        let mut a = formed("parallel", 2);
        a.parts = vec![
            part("Parser", "Write the parser", &["src/parse.rs", "../out.rs"]),
            part("", "Write the printer", &["src\\print.rs"]),
            part("Tests", "Write the tests", &[]),
        ];
        let o = one(a);
        assert_eq!((o.formation.as_str(), o.starlings), ("parallel", 3));
        assert_eq!(o.parts.len(), 3);
        assert_eq!(o.parts[0].files, ["src/parse.rs"]);
        assert_eq!(o.parts[1].files, ["src/print.rs"]);
        assert_eq!(
            o.parts[1].title, "Write the printer",
            "a part without a title"
        );
        assert!(
            o.note
                .contains("«../out.rs» is not a path inside the project")
        );
        assert!(
            o.note.contains("2 starlings do not fit parallel: 3"),
            "{}",
            o.note
        );
        assert_eq!(o.models, ["sonnet", "sonnet", "sonnet"]);

        // Past four parts the rest go; a part with nothing to do goes too.
        let mut a = formed("parallel", 4);
        a.parts = (1..=5)
            .map(|i| part(&format!("P{i}"), "Do it", &[]))
            .collect();
        a.parts.insert(1, part("Empty", " ", &[]));
        let o = one(a);
        assert_eq!(o.starlings, 4);
        assert_eq!(
            o.parts.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(),
            ["P1", "P2", "P3", "P4"]
        );
        assert!(o.note.contains("part 2 says nothing to do"), "{}", o.note);
        assert!(o.note.contains("more than 4 parts"), "{}", o.note);

        // Files shared between parts are only noted.
        let mut a = formed("parallel", 2);
        a.parts = vec![
            part("A", "Do A", &["src/lib.rs", "a.rs"]),
            part("B", "Do B", &["src/lib.rs"]),
        ];
        let o = one(a);
        assert_eq!(o.parts[1].files, ["src/lib.rs"]);
        assert_eq!(
            o.note
                .matches("file src/lib.rs is in more than one part")
                .count(),
            1
        );

        // Long texts are clipped.
        let mut a = formed("parallel", 2);
        a.parts = vec![
            part(&"t".repeat(500), &"w".repeat(9000), &[]),
            part("B", "Do B", &[]),
        ];
        let o = one(a);
        assert_eq!(o.parts[0].title.chars().count(), TITLE_CHARS);
        assert_eq!(o.parts[0].what.chars().count(), PART_CHARS);
    }

    #[test]
    fn a_parallel_order_without_two_parts_becomes_solo() {
        for parts in [
            vec![],
            vec![part("Only", "Do it all", &[])],
            vec![part("A", "Do A", &[]), part("B", "", &[])],
        ] {
            let mut a = formed("parallel", 2);
            a.parts = parts;
            let o = one(a);
            assert_eq!((o.formation.as_str(), o.starlings), ("solo", 1));
            assert!(o.parts.is_empty());
            assert_eq!(o.models, ["sonnet"]);
            assert!(
                o.note.contains("parallel needs 2 to 4 parts: solo"),
                "{}",
                o.note
            );
            assert!(!o.note.contains("starlings do not fit"), "{}", o.note);
        }
    }

    #[test]
    fn a_debate_needs_exactly_two_positions() {
        let mut a = formed("debate", 2);
        a.positions = vec!["p".repeat(2000), "Use a tree".into()];
        let o = one(a);
        assert_eq!((o.formation.as_str(), o.starlings), ("debate", 2));
        assert_eq!(o.positions[0].chars().count(), POSITION_CHARS);
        assert_eq!(o.positions[1], "Use a tree");
        for positions in [
            vec!["Use a table".to_owned()],
            vec!["Use a table".to_owned(), "  ".to_owned()],
            vec!["A".to_owned(), "B".to_owned(), "C".to_owned()],
            vec![],
        ] {
            let mut a = formed("debate", 2);
            a.positions = positions.clone();
            let o = one(a);
            assert_eq!(
                (o.formation.as_str(), o.starlings),
                ("solo", 1),
                "{positions:?}"
            );
            assert!(o.positions.is_empty());
            assert!(
                o.note.contains("debate needs exactly 2 positions: solo"),
                "{}",
                o.note
            );
        }
    }

    #[test]
    fn a_relay_keeps_at_most_one_clipped_leg_per_starling() {
        let mut a = formed("relay", 2);
        a.legs = vec!["l".repeat(2000), "Second".into(), "Third".into()];
        let o = one(a);
        assert_eq!(o.legs.len(), 2);
        assert_eq!(o.legs[0].chars().count(), LEG_CHARS);
        assert!(o.note.contains("3 legs for 2 starlings"), "{}", o.note);
        // Fewer legs than starlings, or none, is fine; trailing empty ones go.
        let mut a = formed("relay", 3);
        a.legs = vec!["".into(), "Second".into(), " ".into()];
        let o = one(a);
        assert_eq!(
            (o.starlings, o.legs.clone()),
            (3, vec![String::new(), "Second".into()])
        );
        let o = one(formed("relay", 3));
        assert!(o.legs.is_empty() && o.note.is_empty(), "{}", o.note);
    }

    #[test]
    fn what_a_formation_does_not_use_is_dropped_with_a_note() {
        let mut a = formed("solo", 1);
        a.parts = vec![part("A", "Do A", &[])];
        a.positions = positions();
        a.legs = vec!["First".into()];
        a.models = vec!["sonnet".into(), "opus".into()];
        let o = one(a);
        assert!(o.parts.is_empty() && o.positions.is_empty() && o.legs.is_empty());
        assert_eq!(o.models, ["sonnet"]);
        for field in [
            "parts only fit parallel",
            "positions only fit debate",
            "legs only fit relay",
        ] {
            assert!(o.note.contains(field), "{field}: {}", o.note);
        }
        assert!(o.note.contains("2 models for 1 starling"), "{}", o.note);
    }

    #[test]
    fn a_chorus_on_one_model_gets_distinct_models_of_the_same_kind() {
        // Sonnet: the nearest tiers first, the more capable on a tie.
        let o = one(formed("chorus", 3));
        assert_eq!(o.models, ["sonnet", "opus", "haiku"]);
        assert!(o.note.is_empty(), "{}", o.note);
        // Never a model outside the plan, even for the most capable seat.
        let mut a = formed("chorus", 4);
        a.model = "opus".into();
        let o = one(a);
        assert_eq!(o.models, ["opus", "sonnet", "haiku", "opus"]);
        assert!(!o.models.iter().any(|m| m == "fable"));
        assert!(
            o.note.contains("only 3 distinct models on offer"),
            "{}",
            o.note
        );
        // A local chorus stays local, and an unrestricted one unrestricted: with one such model, it repeats.
        let mut a = formed("chorus", 3);
        a.location = "local".into();
        a.unrestricted = true;
        a.model = "ollama:huihui_ai/qwen3.8-abliterated:27b".into();
        let o = one(a);
        assert_eq!(o.models, [o.model.as_str(); 3]);
        assert!(
            o.note.contains("only 1 distinct model on offer"),
            "{}",
            o.note
        );
        let mut a = formed("chorus", 2);
        a.location = "local".into();
        a.model = "ollama:qwen3.8:27b".into();
        let o = one(a);
        assert_eq!(o.models, ["ollama:qwen3.8:27b", "ollama:qwen3.8:27b"]);
    }

    #[test]
    fn the_models_a_head_lists_are_kept_when_they_fit_and_replaced_when_not() {
        // Two valid distinct models are kept as they are.
        let mut a = formed("chorus", 2);
        a.models = vec!["sonnet".into(), "haiku".into()];
        let o = one(a);
        assert_eq!(o.models, ["sonnet", "haiku"]);
        assert!(o.note.is_empty(), "{}", o.note);
        // A repeat in a chorus is replaced by a distinct one.
        let mut a = formed("chorus", 3);
        a.models = vec!["sonnet".into(), "sonnet".into(), "haiku".into()];
        let o = one(a);
        assert_eq!(o.models, ["sonnet", "opus", "haiku"]);
        assert!(
            o.note.contains("sonnet is already in the chorus"),
            "{}",
            o.note
        );
        // A remote model in a local order runs where the order does.
        let mut a = formed("relay", 2);
        a.location = "local".into();
        a.model = "ollama:qwen3.8:27b".into();
        a.models = vec!["ollama:qwen3.8:27b".into(), "opus".into()];
        let o = one(a);
        assert_eq!(o.models, ["ollama:qwen3.8:27b", "ollama:qwen3.8:27b"]);
        assert!(
            o.note.contains("model «opus» does not fit a local order"),
            "{}",
            o.note
        );
        // A model that refuses different work from the order's is replaced.
        let mut a = formed("chorus", 2);
        a.location = "local".into();
        a.model = "ollama:qwen3.8:27b".into();
        a.models = vec![
            "ollama:qwen3.8:27b".into(),
            "ollama:huihui_ai/qwen3.8-abliterated:27b".into(),
        ];
        let o = one(a);
        assert_eq!(o.models, ["ollama:qwen3.8:27b", "ollama:qwen3.8:27b"]);
        assert!(
            o.note.contains("does not refuse the same work"),
            "{}",
            o.note
        );
        // Other formations may give each starling its own model; one not given is the order's.
        let mut a = formed("parallel", 3);
        a.parts = vec![
            part("A", "a", &[]),
            part("B", "b", &[]),
            part("C", "c", &[]),
        ];
        a.models = vec!["sonnet".into(), "haiku".into()];
        let o = one(a);
        assert_eq!(o.models, ["sonnet", "haiku", "sonnet"]);
        // The first is always the order's own model.
        let mut a = formed("relay", 2);
        a.models = vec!["haiku".into(), "opus".into()];
        let o = one(a);
        assert_eq!(o.models, ["sonnet", "opus"]);
        assert!(
            o.note
                .contains("the first model «haiku» is not the order's"),
            "{}",
            o.note
        );
    }

    #[test]
    fn the_bar_is_the_done_when_as_written() {
        let mut a = order("x");
        a.done_when = format!("  {}  ", "d".repeat(3000));
        let o = one(a);
        assert_eq!(o.bar, o.done_when);
        assert_eq!(o.bar.chars().count(), DONE_CHARS);
    }

    #[test]
    fn the_offered_models_follow_the_settings() {
        let refs = |key: &str, value: serde_json::Value| {
            let eff = crate::settings::effective(&[(key.to_owned(), value)], &[]);
            offered_for(&eff)
                .into_iter()
                .map(|o| o.model_ref)
                .collect::<Vec<_>>()
        };
        let has = |list: Vec<String>, m: &str| list.iter().any(|x| x == m);
        assert!(!has(
            refs("models.outside_plan", serde_json::json!(["fable"])),
            "fable"
        ));
        assert!(has(
            refs("models.outside_plan", serde_json::json!([])),
            "fable"
        ));
        assert!(has(
            refs("starling.model", serde_json::json!("claude-opus-5-5")),
            "claude-opus-5-5"
        ));
    }

    #[test]
    fn rounds_are_clamped_to_the_brakes() {
        let mut a = order("x");
        a.rounds = 9;
        let o = one(a);
        assert_eq!(o.rounds, MAX_ROUNDS);
        assert!(o.note.contains("9 rounds"));
        let mut a = order("x");
        a.rounds = 0;
        assert_eq!(one(a).rounds, MAX_ROUNDS);
        let mut a = order("x");
        a.rounds = 1;
        assert_eq!(one(a).rounds, 1);
    }

    #[test]
    fn an_unknown_effort_becomes_auto() {
        let mut a = order("x");
        a.effort = "turbo".into();
        let o = one(a);
        assert_eq!(o.effort, "auto");
        assert!(o.note.contains("turbo"));
        let mut a = order("x");
        a.effort = "XHIGH".into();
        assert_eq!(one(a).effort, "xhigh");
    }

    #[test]
    fn a_full_claude_id_is_offered_as_remote_and_restricted() {
        let id = "claude-opus-5-5";
        let m = offered_models(id, &outside());
        let full = m.iter().find(|o| o.model_ref == id).expect("offered");
        assert_eq!(
            (full.location, full.restricted, full.tier),
            (Location::Remote, true, 5)
        );
        let mut a = order("x");
        a.model = id.into();
        let o = run(vec![a], id).unwrap().remove(0);
        assert_eq!((o.model.as_str(), o.location.as_str()), (id, "remote"));
        assert!(o.note.is_empty(), "{}", o.note);
        // Not configured, it is not on offer, and the order gets the most capable remote model instead.
        let mut a = order("x");
        a.model = id.into();
        assert_eq!(one(a).model, "opus");
        // A model outside the owner's plan is offered only when the owner set it for the starlings.
        let offers = |starling: &str| {
            offered_models(starling, &outside())
                .iter()
                .any(|o| o.model_ref == "fable")
        };
        assert!(!offers("sonnet") && offers("fable"));
        // Text-only models of other providers are never offered: they cannot work in a worktree.
        assert!(
            !offered_models("sonnet", &outside())
                .iter()
                .any(|o| o.model_ref.starts_with("openai:"))
        );
    }

    #[test]
    fn a_model_that_runs_elsewhere_is_swapped_for_one_that_runs_there() {
        let mut a = order("x");
        a.location = "local".into();
        a.model = "sonnet".into();
        let o = one(a);
        assert_eq!(o.model, "ollama:qwen3.8:27b");
        assert_eq!(o.location, "local");
        assert!(o.note.contains("does not fit a local order"), "{}", o.note);
        // No location given: the model's own.
        let mut a = order("x");
        a.location = String::new();
        a.model = "ollama:qwen3.8:27b".into();
        assert_eq!(one(a).location, "local");
    }

    #[test]
    fn an_unrestricted_local_order_gets_the_abliterated_model() {
        let mut a = order("x");
        a.location = "local".into();
        a.unrestricted = true;
        a.model = "ollama:qwen3.8:27b".into();
        let o = one(a);
        assert_eq!(o.model, "ollama:huihui_ai/qwen3.8-abliterated:27b");
        assert!(o.unrestricted);
    }

    #[test]
    fn a_remote_unrestricted_order_is_moved_to_local() {
        let mut a = order("x");
        a.unrestricted = true;
        let o = run(vec![a.clone()], "sonnet").unwrap().remove(0);
        assert_eq!(o.location, "local");
        assert!(o.unrestricted);
        assert_eq!(o.model, "ollama:huihui_ai/qwen3.8-abliterated:27b");
        assert!(
            o.note
                .contains("no remote model accepts unrestricted work: moved to local"),
            "{}",
            o.note
        );
        // Asked for local from the start, nothing is moved.
        a.location = "local".into();
        a.model = "ollama:huihui_ai/qwen3.8-abliterated:27b".into();
        let o = one(a);
        assert_eq!(o.location, "local");
        assert!(o.note.is_empty(), "{}", o.note);
    }

    fn model_veto(value: &str) -> Veto {
        Veto {
            kind: vigia::VetoKind::Model,
            value: value.into(),
            note: String::new(),
        }
    }

    #[test]
    fn a_vetoed_model_is_replaced_in_the_first_seat_by_the_most_capable_allowed_one() {
        let vetoes = [model_veto("opus")];
        let mut a = order("x");
        a.model = "opus".into();
        let o = run_under(vec![a], "sonnet", &vetoes).unwrap().remove(0);
        assert_ne!(o.model, "opus");
        assert!(!o.models.contains(&"opus".to_owned()), "{:?}", o.models);
        assert!(
            o.note
                .contains("model opus is vetoed by the owner: replaced"),
            "{}",
            o.note
        );
        // The most capable model of those left, not just any.
        let best = offered_models("sonnet", &outside())
            .into_iter()
            .filter(|m| m.location_key() == "remote" && m.model_ref != "opus")
            .max_by_key(|m| m.tier)
            .unwrap();
        assert_eq!(o.model, best.model_ref);
    }

    #[test]
    fn a_vetoed_model_is_replaced_in_the_other_seats() {
        let vetoes = [model_veto("haiku")];
        // Outside a chorus, by the order's own model.
        let mut a = formed("relay", 3);
        a.models = vec!["sonnet".into(), "haiku".into(), "haiku".into()];
        let o = run_under(vec![a], "sonnet", &vetoes).unwrap().remove(0);
        assert_eq!(o.models, ["sonnet", "sonnet", "sonnet"]);
        assert_eq!(
            o.note
                .matches("model haiku is vetoed by the owner: replaced")
                .count(),
            2,
            "{}",
            o.note
        );
        // In a chorus, by a distinct model of the same kind.
        let mut a = formed("chorus", 2);
        a.models = vec!["sonnet".into(), "haiku".into()];
        let o = run_under(vec![a], "sonnet", &vetoes).unwrap().remove(0);
        assert_eq!(o.models, ["sonnet", "opus"]);
        assert!(
            o.note
                .contains("model haiku is vetoed by the owner: replaced"),
            "{}",
            o.note
        );
    }

    #[test]
    fn the_models_on_offer_leave_out_the_vetoed_ones() {
        let all = |eff: &[Effective]| -> Vec<String> {
            offered_for(eff).into_iter().map(|m| m.model_ref).collect()
        };
        let none = crate::settings::effective(&[], &[]);
        assert!(all(&none).contains(&"opus".to_owned()));
        let global = vec![(
            "vigia.vetoes".to_owned(),
            serde_json::json!([{"kind": "model", "value": "opus"}]),
        )];
        let eff = crate::settings::effective(&global, &[]);
        let left = all(&eff);
        assert!(!left.contains(&"opus".to_owned()), "{left:?}");
        assert!(left.contains(&"sonnet".to_owned()), "{left:?}");
    }

    #[test]
    fn the_orders_own_fallback_model_is_not_a_vetoed_one() {
        let (d, s) = (dept(), songs());
        let m = offered_models("sonnet", &outside());
        let vetoes = [model_veto("sonnet")];
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes: &vetoes,
            fallback_model: "sonnet",
            fallback_effort: "auto",
            phase: Phase::Product,
            piece_size: "normal",
            askable: &[],
            ask_chain: &[],
        };
        let piece = Task::default();
        let o = fallback_order(&piece, &ctx);
        assert_ne!(o.model, "sonnet");
        assert_eq!(o.models, std::slice::from_ref(&o.model));
        assert!(
            o.note.contains("model sonnet is vetoed by the owner"),
            "{}",
            o.note
        );
    }

    #[test]
    fn songs_are_known_refs_without_repeats_and_at_most_five() {
        let mut a = order("x");
        a.songs = vec![
            "engineering.clean_code".into(),
            "engineering.clean_code".into(),
            "engineering.optimisation".into(),
            "art.illustration".into(),
        ];
        let o = one(a);
        assert_eq!(
            o.songs,
            ["engineering.clean_code", "engineering.optimisation"]
        );
        assert!(o.note.contains("art.illustration"));
        let d = dept();
        let mut s = songs();
        for i in 0..8 {
            s.push(song(&format!("engineering.s{i}"), &format!("S{i}")));
        }
        let m = offered_models("sonnet", &outside());
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes: &[],
            fallback_model: "sonnet",
            fallback_effort: "auto",
            phase: Phase::Product,
            piece_size: "normal",
            askable: &[],
            ask_chain: &[],
        };
        let mut a = order("x");
        a.songs = s.iter().map(|k| k.reference.clone()).collect();
        let got = fit(
            &HeadAnswer {
                orders: vec![a],
                ..Default::default()
            },
            &ctx,
        )
        .unwrap()
        .orders;
        assert_eq!(got[0].songs.len(), MAX_SONGS);
    }

    #[test]
    fn files_stay_inside_the_project() {
        let mut a = order("x");
        a.files = vec![
            "src/main.rs".into(),
            " ui\\app.tsx ".into(),
            "/etc/passwd".into(),
            "D:/data/report.txt".into(),
            "../outside.txt".into(),
            "src/../../up.txt".into(),
            "".into(),
            "src/main.rs".into(),
        ];
        let o = one(a);
        assert_eq!(o.files, ["src/main.rs", "ui/app.tsx"]);
        assert_eq!(o.note.matches("not a path inside the project").count(), 4);
        let mut a = order("x");
        a.files = (0..40).map(|i| format!("f{i}.txt")).collect();
        let o = one(a);
        assert_eq!(o.files.len(), MAX_FILES);
        assert!(o.note.contains("more than 30 files"));
    }

    #[test]
    fn delivers_defaults_to_a_change_and_size_to_the_pieces() {
        let mut a = order("x");
        a.delivers = "poem".into();
        a.size = "huge".into();
        let o = one(a);
        assert_eq!((o.delivers.as_str(), o.size.as_str()), ("change", "normal"));
        let mut a = order("x");
        a.delivers = "Report".into();
        assert_eq!(one(a).delivers, "report");
    }

    #[test]
    fn after_keeps_only_earlier_orders_of_the_list() {
        let mut first = order("a");
        first.after = vec![1, 2];
        let mut dropped = order("b");
        dropped.what = String::new();
        let mut third = order("c");
        third.after = vec![1, 2, 3, 9];
        let got = run(vec![first, dropped, third], "sonnet").unwrap();
        assert_eq!(got.len(), 2);
        assert!(got[0].after.is_empty());
        // The head's 3rd is the 2nd kept; its «after 1» maps to the 1st, the dropped 2nd and itself go.
        assert_eq!((got[1].position, got[1].after.clone()), (2, vec![1]));
        assert_eq!(got[1].note.matches("is not an earlier order").count(), 3);
    }

    #[test]
    fn only_the_first_orders_up_to_the_limit_are_kept() {
        let all: Vec<OrderAnswer> = (0..MAX_ORDERS + 3)
            .map(|i| order(&format!("o{i}")))
            .collect();
        let got = run(all, "sonnet").unwrap();
        assert_eq!(got.len(), MAX_ORDERS);
        assert_eq!(got.last().unwrap().position, MAX_ORDERS as i64);
    }

    #[test]
    fn the_code_made_order_covers_the_piece_without_what_direction_told_its_head() {
        let d = dept();
        let (s, m) = (songs(), offered_models("sonnet", &outside()));
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes: &[],
            fallback_model: "ollama:qwen3.8:27b",
            fallback_effort: "high",
            phase: Phase::Product,
            piece_size: "large",
            askable: &[],
            ask_chain: &[],
        };
        let piece = Task {
            id: 4,
            title: "Menú".into(),
            objective: format!(
                "Build the menu{}R-1, engineering):\nAssignment: SECRET",
                crate::direction::plan::FROM_DIRECTION
            ),
            done_when: "it shows".into(),
            size: "large".into(),
            ..Default::default()
        };
        let o = fallback_order(&piece, &ctx);
        assert_eq!(o.what, "Build the menu");
        assert_eq!(
            (o.model.as_str(), o.location.as_str(), o.effort.as_str()),
            ("ollama:qwen3.8:27b", "local", "high")
        );
        assert_eq!(
            (o.formation.as_str(), o.rounds, o.size.as_str()),
            ("solo", 3, "large")
        );
        assert_eq!(o.models, ["ollama:qwen3.8:27b"]);
        assert_eq!(o.bar, "it shows");
        assert!(!o.note.is_empty());
    }

    #[test]
    fn the_plan_text_names_every_order_by_its_code() {
        let mut a = order("a");
        a.title = "Plan".into();
        a.delivers = "report".into();
        let mut b = order("b");
        b.title = "Build".into();
        b.after = vec![1];
        let got = Fitted {
            orders: run(vec![a, b], "sonnet").unwrap(),
            ..Default::default()
        };
        let text = render_plan(12, 0, "Two steps", &["chose sonnet".into()], &got);
        assert!(text.starts_with("Two steps\n\nSettled:\n- chose sonnet\n\nWork orders:\n"));
        assert!(
            text.contains("- W-12.1 implementation (report, solo, sonnet/medium, remote): Plan")
        );
        assert!(text.contains(
            "- W-12.2 implementation (change, solo, sonnet/medium, remote, after W-12.1): Build"
        ));
        assert_eq!(code(3, 2), "W-3.2");

        let mut split = formed("parallel", 2);
        split.parts = vec![part("A", "a", &[]), part("B", "b", &[])];
        let got = Fitted {
            orders: run(vec![split, formed("chorus", 2)], "sonnet").unwrap(),
            ..Default::default()
        };
        let text = render_plan(12, 0, "", &[], &got);
        assert!(
            text.contains("(change, parallel, sonnet/medium, remote, parts 2): Do it"),
            "{text}"
        );
        assert!(
            text.contains("(change, chorus, sonnet/medium, remote, models sonnet opus): Do it"),
            "{text}"
        );
        assert!(!text.contains("New specialties"), "{text}");
    }

    #[test]
    fn the_plan_text_shows_the_new_specialties_and_what_was_changed_in_them() {
        let d = dept();
        let s = songs();
        let m = offered_models("sonnet", &outside());
        let ctx = FitContext {
            department: &d,
            songs: &s,
            models: &m,
            vetoes: &[],
            fallback_model: "sonnet",
            fallback_effort: "auto",
            piece_size: "normal",
            askable: &[],
            ask_chain: &[],
            phase: Phase::Product,
        };
        let mut o = order("x");
        o.made_to_measure = vec!["Loom tuner".into()];
        let a = HeadAnswer {
            orders: vec![o],
            new_specialties: vec![NewSpecialtyAnswer {
                name: "Loom tuner".into(),
                kind: "starling".into(),
                what: "Tunes\nlooms".into(),
                songs: vec!["engineering.clean_code".into(), "nope.song".into()],
            }],
            ..Default::default()
        };
        let got = fit(&a, &ctx).unwrap();
        assert_eq!(got.specialties.len(), 1);
        let text = render_plan(12, 0, "", &[], &got);
        assert!(text.contains("- W-12.1 Loom tuner ("), "{text}");
        assert!(
            text.contains("New specialties:\n- Loom tuner (starling): Tunes looms"),
            "{text}"
        );
        assert!(
            text.contains(
                "Changed in the new specialties:\n- song «nope.song» of new specialty «Loom tuner» is unknown: dropped"
            ),
            "{text}"
        );
    }

    #[test]
    fn manual_mode_moves_what_the_head_would_settle_into_its_question() {
        let settled = vec!["Use sonnet\nfor the parser".to_owned(), " ".to_owned()];
        let auto = head_call(&settled, "", false);
        assert_eq!(auto.settled, ["Use sonnet for the parser"]);
        assert!(auto.ask.is_empty());
        let manual = head_call(&settled, "", true);
        assert!(manual.settled.is_empty());
        assert_eq!(manual.confirm, ["Use sonnet for the parser"]);
        assert!(
            manual
                .ask
                .contains("yours to confirm:\n- Use sonnet for the parser")
        );
        let both = head_call(&settled, "Which colour?", true);
        assert!(
            both.ask
                .starts_with("Which colour?\n\nAlso yours to confirm (manual mode):\n- Use")
        );
    }
}
