//! The songs library: texts of instructions and know-how a starling carries for a work order. A song belongs to a
//! department and is named `<department key>.<song key>`. The house's songs (no project) are the global layer every
//! project sees; a project may add its own, which start at the project layer.
//!
//! Each layer is a line of versions, numbered 1, 2, 3…: global (no project, no task), project (project P) and order
//! (project P, work order T). At a layer the text is that line's newest version; when the line has none, or its
//! newest one inherits, the text comes from the layer above. A project veto takes a song out of the project (heads
//! cannot pick it and no order gets it); an order veto takes it out of that order only. Resolution here is pure; the
//! database side is in [`store`].

pub mod gaps;
pub mod store;
#[cfg(test)]
mod tests;

use serde::Serialize;

pub use gaps::{
    DECLINED_IN_PROMPT, GAPS_IN_PROMPT, Gap, GapKind, GapReport, Recorded, SONG_GAP_REPEATS,
    coach_gaps_or_none, department_songs_or_none, gap_decision, owner_chose, record_gap,
};
pub use store::{Applied, CoachGaps, Kept, NewSong, SongError, SongStore};

/// Longest song name.
pub const NAME_MAX: usize = 80;
/// Longest song text, in characters.
pub const BODY_MAX: usize = 12_000;
/// Longest note on a version.
pub const NOTE_MAX: usize = 300;

/// The layers, from the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Global,
    Project,
    Order,
}

impl Layer {
    pub fn as_str(self) -> &'static str {
        match self {
            Layer::Global => "global",
            Layer::Project => "project",
            Layer::Order => "order",
        }
    }
}

/// Where the library is read or written: the house's layer, a project's, or one of its work orders'.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum At {
    Global,
    Project(i64),
    /// A project and the task id of one of its work orders.
    Order(i64, i64),
}

impl At {
    pub fn layer(self) -> Layer {
        match self {
            At::Global => Layer::Global,
            At::Project(_) => Layer::Project,
            At::Order(..) => Layer::Order,
        }
    }

    pub fn project(self) -> Option<i64> {
        match self {
            At::Global => None,
            At::Project(p) | At::Order(p, _) => Some(p),
        }
    }

    pub fn task(self) -> Option<i64> {
        match self {
            At::Order(_, t) => Some(t),
            _ => None,
        }
    }

    /// The layer above, if any.
    pub fn above(self) -> Option<At> {
        match self {
            At::Global => None,
            At::Project(_) => Some(At::Global),
            At::Order(p, _) => Some(At::Project(p)),
        }
    }

    /// Whether a version of a song belongs to this layer's line.
    fn holds(self, v: &Version) -> bool {
        v.project == self.project() && v.task == self.task()
    }
}

/// Who wrote a song or one of its versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Seed,
    Owner,
    Silbo,
}

impl Author {
    pub fn as_str(self) -> &'static str {
        match self {
            Author::Seed => "seed",
            Author::Owner => "owner",
            Author::Silbo => "silbo",
        }
    }

    pub fn parse(s: &str) -> Option<Author> {
        match s {
            "seed" => Some(Author::Seed),
            "owner" => Some(Author::Owner),
            "silbo" => Some(Author::Silbo),
            _ => None,
        }
    }
}

/// A song as the library holds it, without its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub id: i64,
    pub department: String,
    pub key: String,
    pub name: String,
    /// Set for a project's own song.
    pub project: Option<i64>,
    pub origin: Author,
}

impl Song {
    pub fn reference(&self) -> String {
        format!("{}.{}", self.department, self.key)
    }

    /// The layer the song's text starts at: global for the house's, project for a project's own.
    pub fn starts_at(&self) -> Layer {
        if self.project.is_some() {
            Layer::Project
        } else {
            Layer::Global
        }
    }

    /// Whether the song exists at all where `at` reads: a project's own song only in that project.
    pub fn seen_at(&self, at: At) -> bool {
        self.project.is_none_or(|p| at.project() == Some(p))
    }
}

/// One version in one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    #[serde(skip)]
    pub project: Option<i64>,
    #[serde(skip)]
    pub task: Option<i64>,
    pub layer: Layer,
    pub version: i64,
    /// Empty when the version inherits.
    pub body: String,
    pub inherit: bool,
    pub author: Author,
    pub note: String,
    pub created_at: i64,
}

/// A recorded veto: task 0 is the whole project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Veto {
    pub project: i64,
    pub task: i64,
}

/// A song as one layer sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolved {
    pub id: i64,
    /// `<department key>.<song key>`.
    pub reference: String,
    pub name: String,
    pub department: String,
    /// A project's own song (not the house's).
    pub custom: bool,
    pub origin: Author,
    /// The layer the text comes from: the asked one, or one above it when the asked one inherits.
    pub layer: Layer,
    /// The number of the version whose text is used, in its layer's line.
    pub version: i64,
    pub body: String,
    /// Where the song is vetoed for the asked layer: project (the whole project) or order (this order only).
    pub vetoed: Option<Layer>,
}

/// The newest version of a layer's line, if it has any.
pub fn newest(versions: &[Version], at: At) -> Option<&Version> {
    versions
        .iter()
        .filter(|v| at.holds(v))
        .max_by_key(|v| v.version)
}

/// Whether the layer's line currently takes its text from the layer above: it has no version, or its newest
/// inherits.
pub fn inherits(versions: &[Version], at: At) -> bool {
    newest(versions, at).is_none_or(|v| v.inherit)
}

/// The versions of one layer's line, newest first.
pub fn line(versions: &[Version], at: At) -> Vec<Version> {
    let mut out: Vec<Version> = versions.iter().filter(|v| at.holds(v)).cloned().collect();
    out.sort_by_key(|v| std::cmp::Reverse(v.version));
    out
}

/// Where a song is vetoed for `at`: a project veto covers the project and all its orders, an order veto that order.
pub fn vetoed(vetoes: &[Veto], at: At) -> Option<Layer> {
    let project = at.project()?;
    if vetoes.iter().any(|v| v.project == project && v.task == 0) {
        return Some(Layer::Project);
    }
    let task = at.task()?;
    vetoes
        .iter()
        .any(|v| v.project == project && v.task == task)
        .then_some(Layer::Order)
}

/// The song as `at` sees it, from its versions and vetoes (those of other projects and orders are ignored). None
/// when the song is not seen there (another project's own, or a project's own read at the global layer) or no layer
/// up to where it starts has a text.
pub fn resolve(song: &Song, versions: &[Version], vetoes: &[Veto], at: At) -> Option<Resolved> {
    if !song.seen_at(at) {
        return None;
    }
    let mut layer = Some(at);
    let used = loop {
        let here = layer.filter(|l| l.layer() >= song.starts_at())?;
        match newest(versions, here) {
            Some(v) if !v.inherit => break v,
            _ => layer = here.above(),
        }
    };
    Some(Resolved {
        id: song.id,
        reference: song.reference(),
        name: song.name.clone(),
        department: song.department.clone(),
        custom: song.project.is_some(),
        origin: song.origin,
        layer: used.layer,
        version: used.version,
        body: used.body.clone(),
        vetoed: vetoed(vetoes, at),
    })
}

/// One layer's line of a song, as seen from the asked layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub layer: Layer,
    /// Whether the layer takes its text from the one above (never for the layer the song starts at).
    pub inherits: bool,
    /// Newest first.
    pub versions: Vec<Version>,
}

/// A song as one layer sees it, with the lines from where it starts down to that layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct History {
    #[serde(flatten)]
    pub song: Resolved,
    /// From the top layer down.
    pub lines: Vec<Line>,
}

/// The song as `at` sees it, with each line up to `at`. None when [`resolve`] gives none.
pub fn history(song: &Song, versions: &[Version], vetoes: &[Veto], at: At) -> Option<History> {
    let resolved = resolve(song, versions, vetoes, at)?;
    let mut lines = Vec::new();
    let mut layer = Some(at);
    while let Some(here) = layer.filter(|l| l.layer() >= song.starts_at()) {
        lines.push(Line {
            layer: here.layer(),
            inherits: here.layer() > song.starts_at() && inherits(versions, here),
            versions: line(versions, here),
        });
        layer = here.above();
    }
    lines.reverse();
    Some(History {
        song: resolved,
        lines,
    })
}

/// A reference split into its department and song keys, when it has that shape.
pub fn parse_reference(reference: &str) -> Option<(&str, &str)> {
    let (department, key) = reference.trim().split_once('.')?;
    let valid = |k: &str| {
        (1..=40).contains(&k.len())
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    (valid(department) && valid(key)).then_some((department, key))
}

/// The songs a head may pick from a project's library: every one not vetoed.
pub fn pickable(library: &[Resolved]) -> Vec<Resolved> {
    library
        .iter()
        .filter(|s| s.vetoed.is_none())
        .cloned()
        .collect()
}

/// A project's pickable songs for a head's prompt. A library that cannot be read is logged and leaves the head
/// without songs rather than without its prompt.
pub async fn head_songs_or_none(store: &impl SongStore, project: i64) -> Vec<Resolved> {
    match store.head_songs(project).await {
        Ok(songs) => songs,
        Err(e) => {
            crate::steps::note(format!(
                "songs of project {project} not read for its heads: {e}"
            ));
            Vec::new()
        }
    }
}

/// The songs that reach a work order's starlings: its references in order, each once, read from the order's
/// library; unknown and vetoed ones are left out.
pub fn order_songs<S: AsRef<str>>(references: &[S], library: &[Resolved]) -> Vec<Resolved> {
    let mut out: Vec<Resolved> = Vec::new();
    for r in references {
        let r = r.as_ref().trim();
        if out.iter().any(|s| s.reference == r) {
            continue;
        }
        if let Some(s) = library
            .iter()
            .find(|s| s.reference == r && s.vetoed.is_none())
        {
            out.push(s.clone());
        }
    }
    out
}
