//! The songs library: the seed, resolution through the layers, versions, vetoes, isolation between projects,
//! refusals and the songs a work order carries.

use sqlx::SqlitePool;

use super::*;
use crate::db::tests::store;

const OPT: &str = "engineering.optimisation";
const CLEAN: &str = "engineering.clean_code";
const A11Y: &str = "uiux.accessibility";
const SECRETS: &str = "security.secrets";

async fn project(pool: &SqlitePool, name: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO projects(name, created_at, updated_at) VALUES (?, 0, 0) RETURNING id",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn task(pool: &SqlitePool, project: i64, parent: Option<i64>, title: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO tasks(project_id, parent_id, title, department, created_at, updated_at, state_changed_at)
         VALUES (?, ?, ?, 'engineering', 0, 0, 0) RETURNING id",
    )
    .bind(project)
    .bind(parent)
    .bind(title)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A work order of a new piece of the project, carrying `songs` (space-separated references).
async fn order(pool: &SqlitePool, project: i64, songs: &str) -> i64 {
    let piece = task(pool, project, None, "Piece").await;
    let id = task(pool, project, Some(piece), "Order").await;
    sqlx::query(
        "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds,
                                 model, effort, location, songs, created_at)
         VALUES (?, ?, 1, 1, 'backend', 1, 'solo', 1, 'sonnet', 'auto', 'local', ?, 0)",
    )
    .bind(id)
    .bind(piece)
    .bind(songs)
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// A count with one id bound.
async fn count_of(pool: &SqlitePool, sql: &'static str, id: i64) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn refs(songs: &[Resolved]) -> Vec<&str> {
    songs.iter().map(|s| s.reference.as_str()).collect()
}

/// One of the four house songs these tests work with, or a project's own song.
fn is_ours(song: &Resolved) -> bool {
    song.custom || [OPT, CLEAN, A11Y, SECRETS].contains(&song.reference.as_str())
}

/// One field of the `songs` these tests work with, leaving out the house's other default songs.
fn ours_by<'a>(songs: &'a [Resolved], field: impl Fn(&'a Resolved) -> &'a str) -> Vec<&'a str> {
    songs.iter().filter(|s| is_ours(s)).map(field).collect()
}

/// The references of the `songs` these tests work with.
fn ours(songs: &[Resolved]) -> Vec<&str> {
    ours_by(songs, |s| s.reference.as_str())
}

/// How many songs the house starts with.
async fn house_songs(pool: &SqlitePool) -> i64 {
    count(pool, "SELECT count(*) FROM songs WHERE project_id IS NULL").await
}

fn new_song(department: &str, name: &str, body: &str) -> NewSong {
    NewSong {
        department: department.into(),
        name: name.into(),
        body: body.into(),
        note: String::new(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Pure resolution.

fn house(id: i64) -> Song {
    Song {
        id,
        department: "engineering".into(),
        key: "optimisation".into(),
        name: "Optimisation".into(),
        project: None,
        origin: Author::Seed,
    }
}

fn version(at: At, number: i64, body: Option<&str>) -> Version {
    Version {
        project: at.project(),
        task: at.task(),
        layer: at.layer(),
        version: number,
        body: body.unwrap_or("").into(),
        inherit: body.is_none(),
        author: Author::Owner,
        note: String::new(),
        created_at: 0,
    }
}

fn resolved(reference: &str, vetoed: Option<Layer>) -> Resolved {
    Resolved {
        id: 1,
        reference: reference.into(),
        name: reference.into(),
        department: "engineering".into(),
        custom: false,
        origin: Author::Seed,
        layer: Layer::Global,
        version: 1,
        body: "text".into(),
        vetoed,
    }
}

#[test]
fn resolution_takes_the_newest_text_and_walks_up_when_a_layer_inherits() {
    let song = house(1);
    let mut versions = vec![
        version(At::Global, 1, Some("G1")),
        version(At::Global, 2, Some("G2")),
    ];
    let r = resolve(&song, &versions, &[], At::Order(1, 10)).unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Global, 2, "G2")
    );

    versions.push(version(At::Project(1), 1, Some("P1")));
    let r = resolve(&song, &versions, &[], At::Order(1, 10)).unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Project, 1, "P1")
    );
    // Another project's line is not seen.
    let r = resolve(&song, &versions, &[], At::Project(2)).unwrap();
    assert_eq!((r.layer, r.version), (Layer::Global, 2));

    versions.push(version(At::Order(1, 10), 1, Some("O1")));
    let r = resolve(&song, &versions, &[], At::Order(1, 10)).unwrap();
    assert_eq!((r.layer, r.body.as_str()), (Layer::Order, "O1"));
    let r = resolve(&song, &versions, &[], At::Order(1, 11)).unwrap();
    assert_eq!((r.layer, r.body.as_str()), (Layer::Project, "P1"));

    // The project goes back to inheriting: its orders read the global text again, an order with its own keeps it.
    versions.push(version(At::Project(1), 2, None));
    let r = resolve(&song, &versions, &[], At::Order(1, 11)).unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Global, 2, "G2")
    );
    let r = resolve(&song, &versions, &[], At::Order(1, 10)).unwrap();
    assert_eq!(r.layer, Layer::Order);
    assert!(inherits(&versions, At::Project(1)));
    assert!(!inherits(&versions, At::Order(1, 10)));
    assert!(inherits(&versions, At::Order(1, 11)));
    assert!(!inherits(&versions, At::Global));

    let numbers: Vec<i64> = line(&versions, At::Project(1))
        .iter()
        .map(|v| v.version)
        .collect();
    assert_eq!(numbers, [2, 1]);
    assert_eq!(newest(&versions, At::Global).unwrap().version, 2);
    assert!(newest(&versions, At::Project(2)).is_none());
}

#[test]
fn a_projects_own_song_starts_at_its_project_and_is_seen_nowhere_else() {
    let song = Song {
        project: Some(1),
        ..house(2)
    };
    let versions = vec![version(At::Project(1), 1, Some("Own"))];
    assert_eq!(song.starts_at(), Layer::Project);
    assert!(resolve(&song, &versions, &[], At::Global).is_none());
    assert!(resolve(&song, &versions, &[], At::Project(2)).is_none());
    assert!(resolve(&song, &versions, &[], At::Order(2, 5)).is_none());
    let r = resolve(&song, &versions, &[], At::Order(1, 5)).unwrap();
    assert_eq!(
        (r.layer, r.body.as_str(), r.custom),
        (Layer::Project, "Own", true)
    );

    // Nothing above the project layer: a global version of it would never be read.
    let stray = vec![version(At::Global, 1, Some("Stray"))];
    assert!(resolve(&song, &stray, &[], At::Project(1)).is_none());
}

#[test]
fn vetoes_cover_the_project_or_one_order() {
    let project = [Veto {
        project: 1,
        task: 0,
    }];
    assert_eq!(vetoed(&project, At::Project(1)), Some(Layer::Project));
    assert_eq!(vetoed(&project, At::Order(1, 5)), Some(Layer::Project));
    assert_eq!(vetoed(&project, At::Project(2)), None);
    assert_eq!(vetoed(&project, At::Global), None);

    let order = [Veto {
        project: 1,
        task: 5,
    }];
    assert_eq!(vetoed(&order, At::Order(1, 5)), Some(Layer::Order));
    assert_eq!(vetoed(&order, At::Order(1, 6)), None);
    assert_eq!(vetoed(&order, At::Project(1)), None);
    assert_eq!(vetoed(&order, At::Order(2, 5)), None);

    let song = house(1);
    let versions = vec![version(At::Global, 1, Some("G1"))];
    let r = resolve(&song, &versions, &order, At::Order(1, 5)).unwrap();
    assert_eq!(r.vetoed, Some(Layer::Order));
}

#[test]
fn a_history_lists_each_line_from_where_the_song_starts_down_to_the_asked_layer() {
    let song = house(1);
    let versions = vec![
        version(At::Global, 1, Some("G1")),
        version(At::Global, 2, Some("G2")),
        version(At::Project(1), 1, Some("P1")),
        version(At::Project(1), 2, None),
        version(At::Project(2), 1, Some("Theirs")),
        version(At::Order(1, 10), 1, Some("O1")),
    ];
    let numbers = |l: &Line| l.versions.iter().map(|v| v.version).collect::<Vec<_>>();
    let h = history(&song, &versions, &[], At::Order(1, 10)).unwrap();
    assert_eq!((h.song.layer, h.song.body.as_str()), (Layer::Order, "O1"));
    let lines: Vec<(Layer, bool, Vec<i64>)> = h
        .lines
        .iter()
        .map(|l| (l.layer, l.inherits, numbers(l)))
        .collect();
    assert_eq!(
        lines,
        [
            (Layer::Global, false, vec![2, 1]),
            (Layer::Project, true, vec![2, 1]),
            (Layer::Order, false, vec![1]),
        ]
    );
    // Another order of the project has an empty line that inherits; the house sees only its own line.
    let h = history(&song, &versions, &[], At::Order(1, 11)).unwrap();
    assert_eq!(
        (h.song.layer, h.lines[2].inherits, h.lines[2].versions.len()),
        (Layer::Global, true, 0)
    );
    let h = history(&song, &versions, &[], At::Global).unwrap();
    assert_eq!(h.lines.len(), 1);
    // A project's own song has no global line, and is seen nowhere else.
    let own = Song {
        project: Some(1),
        ..house(2)
    };
    let mine = vec![version(At::Project(1), 1, Some("Own"))];
    let h = history(&own, &mine, &[], At::Project(1)).unwrap();
    assert_eq!(
        h.lines
            .iter()
            .map(|l| (l.layer, l.inherits))
            .collect::<Vec<_>>(),
        [(Layer::Project, false)]
    );
    assert!(history(&own, &mine, &[], At::Global).is_none());
}

#[test]
fn references_have_a_department_and_a_song_key() {
    assert_eq!(
        parse_reference(" engineering.clean_code "),
        Some(("engineering", "clean_code"))
    );
    for bad in [
        "",
        "engineering",
        ".clean_code",
        "engineering.",
        "Engineering.clean_code",
        "engineering.clean-code",
        "a.b.c",
        &format!("engineering.{}", "x".repeat(41)),
    ] {
        assert_eq!(parse_reference(bad), None, "{bad}");
    }
}

#[test]
fn heads_pick_and_orders_carry_only_songs_not_vetoed() {
    let library = vec![
        resolved(OPT, None),
        resolved(CLEAN, Some(Layer::Order)),
        resolved(A11Y, Some(Layer::Project)),
        resolved(SECRETS, None),
    ];
    assert_eq!(refs(&pickable(&library)), [OPT, SECRETS]);
    let carried = order_songs(
        &[
            SECRETS,
            "engineering.nope",
            OPT,
            CLEAN,
            A11Y,
            " security.secrets",
            OPT,
        ],
        &library,
    );
    assert_eq!(refs(&carried), [SECRETS, OPT]);
    assert!(order_songs::<&str>(&[], &library).is_empty());
}

// ---------------------------------------------------------------------------------------------------------------
// The database.

#[tokio::test]
async fn the_house_starts_with_its_seeded_songs() {
    let (db, dir) = store("songs-seed").await;
    let songs = db.songs(At::Global).await.unwrap();
    assert_eq!(songs.len() as i64, house_songs(&db.pool).await);
    assert_eq!(ours(&songs), [OPT, CLEAN, A11Y, SECRETS]);
    assert_eq!(
        ours_by(&songs, |s| s.name.as_str()),
        [
            "Optimisation (fast and frugal)",
            "Clean code (patterns, standards, maintainable)",
            "Accessibility",
            "Secrets lookout",
        ]
    );
    for s in &songs {
        assert_eq!(
            (s.layer, s.version, s.origin, s.custom, s.vetoed),
            (Layer::Global, 1, Author::Seed, false, None),
            "{}",
            s.reference
        );
        let words = s.body.split_whitespace().count();
        assert!(
            (80..=250).contains(&words),
            "{}: {words} words",
            s.reference
        );
        let line = db.song_line(At::Global, &s.reference).await.unwrap();
        assert_eq!(line.len(), 1);
        assert_eq!((line[0].author, line[0].inherit), (Author::Seed, false));
    }
    // A project sees the house's songs, with nothing of its own yet.
    let p = project(&db.pool, "Seeded").await;
    let seen = db.songs(At::Project(p)).await.unwrap();
    assert_eq!(refs(&seen), refs(&songs));
    assert!(seen.iter().all(|s| s.layer == Layer::Global && !s.custom));
    assert!(db.song_line(At::Project(p), OPT).await.unwrap().is_empty());
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_global_edit_reaches_projects_and_orders_that_inherit() {
    let (db, dir) = store("songs-inherit").await;
    let p = project(&db.pool, "Inherits").await;
    let o = order(&db.pool, p, OPT).await;
    let r = db
        .write_song(At::Global, OPT, "  Global two  ", "sharper", Author::Owner)
        .await
        .unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Global, 2, "Global two")
    );
    for at in [At::Global, At::Project(p), At::Order(p, o)] {
        let r = db.song(at, OPT).await.unwrap();
        assert_eq!(
            (r.layer, r.version, r.body.as_str()),
            (Layer::Global, 2, "Global two")
        );
    }
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn histories_and_references_are_read_where_the_layer_sees_the_song() {
    let (db, dir) = store("songs-histories").await;
    let p = project(&db.pool, "Histories").await;
    let q = project(&db.pool, "Other").await;
    let o = order(&db.pool, p, OPT).await;
    db.write_song(At::Project(p), OPT, "Project text", "ours", Author::Owner)
        .await
        .unwrap();
    db.write_song(At::Order(p, o), OPT, "Order text", "", Author::Silbo)
        .await
        .unwrap();
    db.veto_song(At::Order(p, o), CLEAN, true).await.unwrap();
    let own = db
        .add_song(
            Some(p),
            new_song("engineering", "Own", "Mine"),
            Author::Owner,
        )
        .await
        .unwrap();

    let all = db.song_histories(At::Order(p, o)).await.unwrap();
    let songs: Vec<Resolved> = all.iter().map(|h| h.song.clone()).collect();
    assert_eq!(songs, db.songs(At::Order(p, o)).await.unwrap());
    let opt = all.iter().find(|h| h.song.reference == OPT).unwrap();
    let lines: Vec<(Layer, bool, usize)> = opt
        .lines
        .iter()
        .map(|l| (l.layer, l.inherits, l.versions.len()))
        .collect();
    assert_eq!(
        lines,
        [
            (Layer::Global, false, 1),
            (Layer::Project, false, 1),
            (Layer::Order, false, 1)
        ]
    );
    assert_eq!(
        (
            opt.lines[1].versions[0].note.as_str(),
            opt.lines[2].versions[0].author
        ),
        ("ours", Author::Silbo)
    );
    let clean = all.iter().find(|h| h.song.reference == CLEAN).unwrap();
    assert_eq!(clean.song.vetoed, Some(Layer::Order));
    let mine = all.iter().find(|h| h.song.id == own.id).unwrap();
    assert_eq!(mine.lines.len(), 2, "project and order lines only");
    // The house and other projects see only their lines and the house's songs.
    let house = db.song_histories(At::Global).await.unwrap();
    assert_eq!(house.len() as i64, house_songs(&db.pool).await);
    assert!(house.iter().all(|h| h.lines.len() == 1));
    let theirs = db.song_histories(At::Project(q)).await.unwrap();
    let opt = theirs.iter().find(|h| h.song.reference == OPT).unwrap();
    assert_eq!(
        (opt.lines[1].inherits, opt.lines[1].versions.len()),
        (true, 0)
    );
    // Layers that do not exist are refused.
    assert!(matches!(
        db.song_histories(At::Project(p + 100)).await,
        Err(SongError::NotFound)
    ));
    assert!(matches!(
        db.song_histories(At::Order(q, o)).await,
        Err(SongError::NotAnOrder)
    ));

    // A reference by id, only where the song is seen.
    let opt_id = db.song(At::Global, OPT).await.unwrap().id;
    for at in [At::Global, At::Project(q), At::Order(p, o)] {
        assert_eq!(db.song_reference(at, opt_id).await.unwrap(), OPT);
    }
    assert_eq!(
        db.song_reference(At::Project(p), own.id).await.unwrap(),
        own.reference
    );
    for at in [At::Global, At::Project(q)] {
        assert!(matches!(
            db.song_reference(at, own.id).await,
            Err(SongError::NotFound)
        ));
    }
    assert!(matches!(
        db.song_reference(At::Global, 999_999).await,
        Err(SongError::NotFound)
    ));
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn overrides_stay_in_their_layer() {
    let (db, dir) = store("songs-override").await;
    let p = project(&db.pool, "Overrides").await;
    let q = project(&db.pool, "Other").await;
    let o = order(&db.pool, p, OPT).await;
    let o2 = order(&db.pool, p, OPT).await;

    db.write_song(At::Project(p), OPT, "Project text", "", Author::Silbo)
        .await
        .unwrap();
    let r = db.song(At::Project(p), OPT).await.unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Project, 1, "Project text")
    );
    let r = db.song(At::Order(p, o), OPT).await.unwrap();
    assert_eq!((r.layer, r.body.as_str()), (Layer::Project, "Project text"));
    assert_eq!(db.song(At::Global, OPT).await.unwrap().layer, Layer::Global);
    assert_eq!(
        db.song(At::Project(q), OPT).await.unwrap().layer,
        Layer::Global
    );

    db.write_song(At::Order(p, o), OPT, "Order text", "", Author::Silbo)
        .await
        .unwrap();
    let r = db.song(At::Order(p, o), OPT).await.unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Order, 1, "Order text")
    );
    let r = db.song(At::Order(p, o2), OPT).await.unwrap();
    assert_eq!((r.layer, r.body.as_str()), (Layer::Project, "Project text"));
    assert_eq!(
        db.song(At::Project(p), OPT).await.unwrap().body,
        "Project text"
    );

    // A newer global text does not reach layers with their own.
    db.write_song(At::Global, OPT, "Global two", "", Author::Owner)
        .await
        .unwrap();
    assert_eq!(
        db.song(At::Order(p, o), OPT).await.unwrap().body,
        "Order text"
    );
    assert_eq!(
        db.song(At::Order(p, o2), OPT).await.unwrap().body,
        "Project text"
    );
    assert_eq!(
        db.song(At::Project(q), OPT).await.unwrap().body,
        "Global two"
    );
    // Other songs are untouched.
    assert_eq!(
        db.song(At::Order(p, o), CLEAN).await.unwrap().layer,
        Layer::Global
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_layer_can_go_back_to_the_text_above() {
    let (db, dir) = store("songs-back").await;
    let p = project(&db.pool, "Back").await;
    let o = order(&db.pool, p, CLEAN).await;
    db.write_song(At::Project(p), CLEAN, "Project text", "", Author::Owner)
        .await
        .unwrap();
    db.write_song(At::Order(p, o), CLEAN, "Order text", "", Author::Owner)
        .await
        .unwrap();

    // The order inherits again: it reads the project's text.
    let r = db
        .inherit_song(At::Order(p, o), CLEAN, "back to the project", Author::Owner)
        .await
        .unwrap();
    assert_eq!(
        (r.layer, r.version, r.body.as_str()),
        (Layer::Project, 1, "Project text")
    );
    let line = db.song_line(At::Order(p, o), CLEAN).await.unwrap();
    assert_eq!(line.len(), 2);
    assert_eq!(
        (
            line[0].version,
            line[0].inherit,
            line[0].body.as_str(),
            line[0].note.as_str()
        ),
        (2, true, "", "back to the project")
    );

    // The project inherits again: project and order read the global text, and follow it.
    let r = db
        .inherit_song(At::Project(p), CLEAN, "", Author::Silbo)
        .await
        .unwrap();
    assert_eq!(
        (r.layer, r.version, r.origin),
        (Layer::Global, 1, Author::Seed)
    );
    db.write_song(At::Global, CLEAN, "Global two", "", Author::Owner)
        .await
        .unwrap();
    for at in [At::Project(p), At::Order(p, o)] {
        let r = db.song(at, CLEAN).await.unwrap();
        assert_eq!(
            (r.layer, r.version, r.body.as_str()),
            (Layer::Global, 2, "Global two")
        );
    }

    // Writing again continues the line's numbering.
    let r = db
        .write_song(At::Project(p), CLEAN, "Project again", "", Author::Owner)
        .await
        .unwrap();
    assert_eq!((r.layer, r.version), (Layer::Project, 3));
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn each_line_numbers_its_own_versions() {
    let (db, dir) = store("songs-lines").await;
    let seeded = count(&db.pool, "SELECT count(*) FROM song_versions").await;
    let p = project(&db.pool, "Lines").await;
    let q = project(&db.pool, "Lines too").await;
    let o = order(&db.pool, p, "").await;
    for (at, texts) in [
        (At::Global, vec!["G2", "G3"]),
        (At::Project(p), vec!["P1", "P2", "P3"]),
        (At::Project(q), vec!["Q1"]),
        (At::Order(p, o), vec!["O1", "O2"]),
    ] {
        for t in texts {
            db.write_song(at, A11Y, t, &format!("wrote {t}"), Author::Silbo)
                .await
                .unwrap();
        }
    }
    let numbers = |line: Vec<Version>| -> Vec<(i64, String)> {
        line.into_iter().map(|v| (v.version, v.body)).collect()
    };
    let s = |v: &[(i64, &str)]| -> Vec<(i64, String)> {
        v.iter().map(|(n, b)| (*n, b.to_string())).collect()
    };
    let global = db.song_line(At::Global, A11Y).await.unwrap();
    assert_eq!(global[2].author, Author::Seed);
    assert_eq!(global[0].author, Author::Silbo);
    assert_eq!(global[0].note, "wrote G3");
    assert_eq!(global[0].layer, Layer::Global);
    assert_eq!(numbers(global)[..2], s(&[(3, "G3"), (2, "G2")])[..]);
    assert_eq!(
        numbers(db.song_line(At::Project(p), A11Y).await.unwrap()),
        s(&[(3, "P3"), (2, "P2"), (1, "P1")])
    );
    assert_eq!(
        numbers(db.song_line(At::Project(q), A11Y).await.unwrap()),
        s(&[(1, "Q1")])
    );
    let order_line = db.song_line(At::Order(p, o), A11Y).await.unwrap();
    assert_eq!(order_line[0].layer, Layer::Order);
    assert_eq!(numbers(order_line), s(&[(2, "O2"), (1, "O1")]));
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM song_versions").await,
        seeded + 2 + 3 + 1 + 2
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn vetoes_take_songs_out_of_a_project_or_one_order() {
    let (db, dir) = store("songs-vetoes").await;
    let p = project(&db.pool, "Vetoes").await;
    let q = project(&db.pool, "Free").await;
    let all = format!("{OPT} {CLEAN} {A11Y} {SECRETS}");
    let o = order(&db.pool, p, &all).await;
    let o2 = order(&db.pool, p, &all).await;
    let oq = order(&db.pool, q, &all).await;

    // A project veto: heads cannot pick it and no order of the project gets it.
    let r = db.veto_song(At::Project(p), A11Y, true).await.unwrap();
    assert_eq!(r.vetoed, Some(Layer::Project));
    db.veto_song(At::Project(p), A11Y, true).await.unwrap();
    let marked = db.songs(At::Project(p)).await.unwrap();
    assert_eq!(marked.len() as i64, house_songs(&db.pool).await);
    for s in &marked {
        let expected = (s.reference == A11Y).then_some(Layer::Project);
        assert_eq!(s.vetoed, expected, "{}", s.reference);
    }
    assert_eq!(
        ours(&db.head_songs(p).await.unwrap()),
        [OPT, CLEAN, SECRETS]
    );
    assert_eq!(
        db.song(At::Order(p, o), A11Y).await.unwrap().vetoed,
        Some(Layer::Project)
    );
    assert_eq!(
        refs(&db.order_songs(o).await.unwrap()),
        [OPT, CLEAN, SECRETS]
    );
    assert_eq!(
        refs(&db.order_songs(o2).await.unwrap()),
        [OPT, CLEAN, SECRETS]
    );
    // Neither the house nor another project is touched.
    assert_eq!(db.song(At::Global, A11Y).await.unwrap().vetoed, None);
    assert_eq!(
        ours(&db.head_songs(q).await.unwrap()),
        [OPT, CLEAN, A11Y, SECRETS]
    );
    assert_eq!(
        refs(&db.order_songs(oq).await.unwrap()),
        [OPT, CLEAN, A11Y, SECRETS]
    );

    // An order veto: only that order loses it; heads still pick it.
    let r = db.veto_song(At::Order(p, o), OPT, true).await.unwrap();
    assert_eq!(r.vetoed, Some(Layer::Order));
    assert_eq!(refs(&db.order_songs(o).await.unwrap()), [CLEAN, SECRETS]);
    assert_eq!(
        refs(&db.order_songs(o2).await.unwrap()),
        [OPT, CLEAN, SECRETS]
    );
    assert_eq!(db.song(At::Project(p), OPT).await.unwrap().vetoed, None);
    assert_eq!(
        ours(&db.head_songs(p).await.unwrap()),
        [OPT, CLEAN, SECRETS]
    );

    // Both are lifted.
    let r = db.veto_song(At::Project(p), A11Y, false).await.unwrap();
    assert_eq!(r.vetoed, None);
    let r = db.veto_song(At::Order(p, o), OPT, false).await.unwrap();
    assert_eq!(r.vetoed, None);
    db.veto_song(At::Order(p, o), OPT, false).await.unwrap();
    assert_eq!(
        ours(&db.head_songs(p).await.unwrap()),
        [OPT, CLEAN, A11Y, SECRETS]
    );
    assert_eq!(
        refs(&db.order_songs(o).await.unwrap()),
        [OPT, CLEAN, A11Y, SECRETS]
    );
    assert_eq!(count(&db.pool, "SELECT count(*) FROM song_vetoes").await, 0);
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_projects_own_songs_stay_in_it() {
    let (db, dir) = store("songs-isolation").await;
    let p = project(&db.pool, "Own").await;
    let q = project(&db.pool, "Elsewhere").await;
    let own = "engineering.rust_style";
    let o = order(&db.pool, p, &format!("{own} {OPT}")).await;
    let oq = order(&db.pool, q, &format!("{own} {OPT}")).await;

    let r = db
        .add_song(
            Some(p),
            new_song("engineering", "Rust style", "Use the 2024 edition idioms."),
            Author::Owner,
        )
        .await
        .unwrap();
    assert_eq!(r.reference, own);
    assert_eq!(
        (r.layer, r.version, r.custom, r.origin, r.vetoed),
        (Layer::Project, 1, true, Author::Owner, None)
    );
    let line = db.song_line(At::Project(p), own).await.unwrap();
    assert_eq!((line.len(), line[0].layer), (1, Layer::Project));

    // Seen in the project and its orders, after the house's songs of the department.
    assert_eq!(
        ours(&db.songs(At::Project(p)).await.unwrap()),
        [OPT, CLEAN, own, A11Y, SECRETS]
    );
    assert_eq!(refs(&db.order_songs(o).await.unwrap()), [own, OPT]);
    // Not by the house nor by another project, which cannot write, veto or read it, even through its orders.
    let house = house_songs(&db.pool).await as usize;
    assert_eq!(db.songs(At::Global).await.unwrap().len(), house);
    assert_eq!(db.songs(At::Project(q)).await.unwrap().len(), house);
    assert!(matches!(
        db.song(At::Project(q), own).await,
        Err(SongError::NotFound)
    ));
    assert!(matches!(
        db.write_song(At::Order(q, oq), own, "Mine", "", Author::Owner)
            .await,
        Err(SongError::NotFound)
    ));
    assert!(matches!(
        db.veto_song(At::Project(q), own, true).await,
        Err(SongError::NotFound)
    ));
    assert_eq!(refs(&db.order_songs(oq).await.unwrap()), [OPT]);
    // An order is read only with its own project.
    assert!(matches!(
        db.write_song(At::Order(p, oq), OPT, "Cross", "", Author::Owner)
            .await,
        Err(SongError::NotAnOrder)
    ));
    assert!(matches!(
        db.veto_song(At::Order(q, o), OPT, true).await,
        Err(SongError::NotAnOrder)
    ));

    // Its orders inherit it and may have their own text; the other project may use the same name for its own.
    db.write_song(At::Order(p, o), own, "Order style", "", Author::Silbo)
        .await
        .unwrap();
    assert_eq!(db.order_songs(o).await.unwrap()[0].body, "Order style");
    let r = db
        .add_song(
            Some(q),
            new_song("engineering", "Rust style", "Theirs."),
            Author::Owner,
        )
        .await
        .unwrap();
    assert_eq!((r.reference.as_str(), r.body.as_str()), (own, "Theirs."));
    assert_eq!(
        db.song(At::Project(p), own).await.unwrap().body,
        "Use the 2024 edition idioms."
    );

    // A new house song is seen everywhere.
    let r = db
        .add_song(
            None,
            new_song("security", "Licence check", "Check every licence."),
            Author::Owner,
        )
        .await
        .unwrap();
    assert_eq!(
        (r.reference.as_str(), r.layer, r.custom),
        ("security.licence_check", Layer::Global, false)
    );
    for at in [At::Global, At::Project(p), At::Order(q, oq)] {
        assert_eq!(
            db.song(at, "security.licence_check").await.unwrap().body,
            "Check every licence."
        );
    }
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn invalid_writes_are_refused() {
    let (db, dir) = store("songs-refusals").await;
    let house = house_songs(&db.pool).await;
    let p = project(&db.pool, "Refusals").await;
    let o = order(&db.pool, p, "").await;
    let piece: i64 = sqlx::query_scalar("SELECT piece_id FROM work_orders WHERE task_id = ?")
        .bind(o)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let invalid = |r: Result<Resolved, SongError>, field: &str| {
        assert!(
            matches!(r, Err(SongError::Invalid(f)) if f == field),
            "{field}: {r:?}"
        );
    };

    // Texts, notes and authors.
    invalid(
        db.write_song(At::Global, OPT, "  \n ", "", Author::Owner)
            .await,
        "body",
    );
    let long = "x".repeat(BODY_MAX + 1);
    invalid(
        db.write_song(At::Global, OPT, &long, "", Author::Owner)
            .await,
        "body",
    );
    let note = "n".repeat(NOTE_MAX + 1);
    invalid(
        db.write_song(At::Global, OPT, "Text", &note, Author::Owner)
            .await,
        "note",
    );
    invalid(
        db.inherit_song(At::Project(p), OPT, &note, Author::Owner)
            .await,
        "note",
    );
    invalid(
        db.write_song(At::Global, OPT, "Text", "", Author::Seed)
            .await,
        "author",
    );
    invalid(
        db.inherit_song(At::Project(p), OPT, "", Author::Seed).await,
        "author",
    );
    invalid(
        db.add_song(None, new_song("engineering", " ", "Text"), Author::Owner)
            .await,
        "name",
    );
    let name = "n".repeat(NAME_MAX + 1);
    invalid(
        db.add_song(None, new_song("engineering", &name, "Text"), Author::Owner)
            .await,
        "name",
    );
    invalid(
        db.add_song(None, new_song("engineering", "Fine", ""), Author::Owner)
            .await,
        "body",
    );
    invalid(
        db.add_song(None, new_song("engineering", "Fine", "Text"), Author::Seed)
            .await,
        "author",
    );

    // References and places.
    invalid(db.song(At::Global, "optimisation").await, "reference");
    invalid(
        db.write_song(
            At::Global,
            "Engineering.optimisation",
            "Text",
            "",
            Author::Owner,
        )
        .await,
        "reference",
    );
    assert!(matches!(
        db.song(At::Global, "engineering.nope").await,
        Err(SongError::NotFound)
    ));
    assert!(matches!(
        db.song_line(At::Global, "nope.optimisation").await,
        Err(SongError::NotFound)
    ));
    assert!(matches!(
        db.write_song(At::Project(p + 100), OPT, "Text", "", Author::Owner)
            .await,
        Err(SongError::NotFound)
    ));
    // A piece is no work order.
    assert!(matches!(
        db.write_song(At::Order(p, piece), OPT, "Text", "", Author::Owner)
            .await,
        Err(SongError::NotAnOrder)
    ));
    // An order of a project that does not exist: the project is not found first.
    assert!(matches!(
        db.write_song(At::Order(p + 100, o), OPT, "Text", "", Author::Owner)
            .await,
        Err(SongError::NotFound)
    ));
    assert!(matches!(
        db.add_song(None, new_song("nope", "Fine", "Text"), Author::Owner)
            .await,
        Err(SongError::UnknownDepartment)
    ));
    assert!(matches!(
        db.add_song(
            Some(p + 100),
            new_song("engineering", "Fine", "Text"),
            Author::Owner
        )
        .await,
        Err(SongError::NotFound)
    ));
    invalid(db.veto_song(At::Global, OPT, true).await, "layer");

    // Inheriting needs a layer above and a line with its own text.
    assert!(matches!(
        db.inherit_song(At::Global, OPT, "", Author::Owner).await,
        Err(SongError::NothingAbove)
    ));
    assert!(matches!(
        db.inherit_song(At::Project(p), OPT, "", Author::Owner)
            .await,
        Err(SongError::AlreadyInherits)
    ));
    assert!(matches!(
        db.inherit_song(At::Order(p, o), OPT, "", Author::Owner)
            .await,
        Err(SongError::AlreadyInherits)
    ));
    db.write_song(At::Project(p), OPT, "Text", "", Author::Owner)
        .await
        .unwrap();
    db.inherit_song(At::Project(p), OPT, "", Author::Owner)
        .await
        .unwrap();
    assert!(matches!(
        db.inherit_song(At::Project(p), OPT, "", Author::Owner)
            .await,
        Err(SongError::AlreadyInherits)
    ));
    let own = db
        .add_song(
            Some(p),
            new_song("engineering", "Own", "Text"),
            Author::Owner,
        )
        .await
        .unwrap();
    assert!(matches!(
        db.inherit_song(At::Project(p), &own.reference, "", Author::Owner)
            .await,
        Err(SongError::NothingAbove)
    ));

    // Names are unique in a department where the song would be seen, whatever the case.
    for (project, department, name) in [
        (None, "engineering", "optimisation (FAST and frugal)"),
        (Some(p), "uiux", "  Accessibility "),
        (Some(p), "engineering", "own"),
        (None, "engineering", "OWN"),
    ] {
        assert!(
            matches!(
                db.add_song(project, new_song(department, name, "Text"), Author::Owner)
                    .await,
                Err(SongError::Exists)
            ),
            "{name}"
        );
    }
    // A free key is found when the name differs but its key is taken.
    let r = db
        .add_song(
            None,
            new_song("engineering", "Optimisation!", "Text"),
            Author::Owner,
        )
        .await
        .unwrap();
    assert_ne!(r.reference, OPT);
    assert!(r.reference.starts_with("engineering.optimisation"));

    // Nothing invalid was written.
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM songs").await,
        house + 2
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_tables_refuse_what_the_library_never_writes() {
    let (db, dir) = store("songs-checks").await;
    let p = project(&db.pool, "Checks").await;
    let o = order(&db.pool, p, "").await;
    let song: i64 = sqlx::query_scalar("SELECT id FROM songs WHERE key = 'optimisation'")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let version = |project: Option<i64>,
                   task: Option<i64>,
                   number: i64,
                   body: &str,
                   inherit: i64| {
        sqlx::query(
            "INSERT INTO song_versions(song_id, project_id, task_id, version, body, inherit, author, created_at)
             VALUES (?, ?, ?, ?, ?, ?, 'owner', 0)",
        )
        .bind(song)
        .bind(project)
        .bind(task)
        .bind(number)
        .bind(body.to_string())
        .bind(inherit)
        .execute(&db.pool)
    };
    assert!(
        version(None, None, 1, "Again", 0).await.is_err(),
        "same version in a line"
    );
    assert!(
        version(None, None, 0, "Zero", 0).await.is_err(),
        "version 0"
    );
    assert!(
        version(Some(p), None, 1, "Text", 1).await.is_err(),
        "inherit with text"
    );
    assert!(
        version(Some(p), None, 1, "  ", 0).await.is_err(),
        "own blank text"
    );
    assert!(
        version(None, Some(o), 1, "Text", 0).await.is_err(),
        "order without project"
    );
    assert!(version(Some(p), None, 1, "", 1).await.is_ok());
    assert!(version(Some(p), Some(o), 1, "Text", 0).await.is_ok());

    let dept: i64 = sqlx::query_scalar(
        "SELECT id FROM departments WHERE key = 'engineering' AND project_id IS NULL",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let add = |key: &str, name: &str, origin: &str| {
        sqlx::query(
            "INSERT INTO songs(department_id, project_id, key, name, position, origin, created_at)
             VALUES (?, NULL, ?, ?, 9, ?, 0)",
        )
        .bind(dept)
        .bind(key.to_string())
        .bind(name.to_string())
        .bind(origin.to_string())
        .execute(&db.pool)
    };
    assert!(add("Bad-Key", "Name", "owner").await.is_err());
    assert!(add("fine", " ", "owner").await.is_err());
    assert!(add("fine", "Name", "someone").await.is_err());
    assert!(
        add("optimisation", "Name", "owner").await.is_err(),
        "same key"
    );

    assert!(
        sqlx::query(
            "INSERT INTO song_vetoes(song_id, project_id, task_id, created_at) VALUES (?, ?, -1, 0)"
        )
        .bind(song)
        .bind(p)
        .execute(&db.pool)
        .await
        .is_err()
    );
    let gap = |department: &str, title: &str, state: &str| {
        sqlx::query(
            "INSERT INTO song_gaps(project_id, department, title, state, created_at, updated_at)
             VALUES (?, ?, ?, ?, 0, 0)",
        )
        .bind(p)
        .bind(department.to_string())
        .bind(title.to_string())
        .bind(state.to_string())
        .execute(&db.pool)
    };
    assert!(gap("engineering", "Missing know-how", "open").await.is_ok());
    assert!(gap("engineering", "Missing", "lost").await.is_err());
    assert!(gap("engineering", " ", "open").await.is_err());
    assert!(gap("Eng ineering", "Missing", "open").await.is_err());
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn an_order_carries_its_references_read_at_its_layer() {
    let (db, dir) = store("songs-order").await;
    let p = project(&db.pool, "Orders").await;
    let o = order(
        &db.pool,
        p,
        &format!("{A11Y}  {OPT} {A11Y} engineering.nope not-a-reference {SECRETS}\n{CLEAN}"),
    )
    .await;
    db.write_song(At::Project(p), OPT, "Project text", "", Author::Owner)
        .await
        .unwrap();
    db.write_song(At::Order(p, o), A11Y, "Order text", "", Author::Silbo)
        .await
        .unwrap();
    db.veto_song(At::Order(p, o), SECRETS, true).await.unwrap();

    let songs = db.order_songs(o).await.unwrap();
    assert_eq!(refs(&songs), [A11Y, OPT, CLEAN]);
    let texts: Vec<(Layer, &str)> = songs.iter().map(|s| (s.layer, s.body.as_str())).collect();
    assert_eq!(
        texts[..2],
        [
            (Layer::Order, "Order text"),
            (Layer::Project, "Project text")
        ]
    );
    assert_eq!(songs[2].layer, Layer::Global);

    // A task that is no work order, an unknown one and an order with no songs carry nothing.
    let piece: i64 = sqlx::query_scalar("SELECT piece_id FROM work_orders WHERE task_id = ?")
        .bind(o)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(db.order_songs(piece).await.unwrap().is_empty());
    assert!(db.order_songs(o + 1000).await.unwrap().is_empty());
    let bare = order(&db.pool, p, "").await;
    assert!(db.order_songs(bare).await.unwrap().is_empty());
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn deleting_an_order_or_a_project_takes_its_layer_with_it() {
    let (db, dir) = store("songs-cascade").await;
    let house = house_songs(&db.pool).await;
    let p = project(&db.pool, "Gone").await;
    let q = project(&db.pool, "Stays").await;
    let o = order(&db.pool, p, OPT).await;
    let o2 = order(&db.pool, p, OPT).await;
    db.write_song(At::Order(p, o), OPT, "Order text", "", Author::Owner)
        .await
        .unwrap();
    db.veto_song(At::Order(p, o), CLEAN, true).await.unwrap();
    db.veto_song(At::Order(p, o2), CLEAN, true).await.unwrap();
    db.veto_song(At::Project(p), A11Y, true).await.unwrap();
    db.write_song(At::Project(q), OPT, "Kept", "", Author::Owner)
        .await
        .unwrap();
    db.veto_song(At::Project(q), A11Y, true).await.unwrap();
    db.add_song(
        Some(p),
        new_song("engineering", "Own", "Text"),
        Author::Owner,
    )
    .await
    .unwrap();

    sqlx::query("DELETE FROM tasks WHERE id = ?")
        .bind(o)
        .execute(&db.pool)
        .await
        .unwrap();
    let versions_of_task = "SELECT count(*) FROM song_versions WHERE task_id = ?";
    let vetoes_of_task = "SELECT count(*) FROM song_vetoes WHERE task_id = ?";
    assert_eq!(count_of(&db.pool, versions_of_task, o).await, 0);
    assert_eq!(count_of(&db.pool, vetoes_of_task, o).await, 0);
    assert_eq!(count_of(&db.pool, vetoes_of_task, o2).await, 1);
    assert_eq!(count_of(&db.pool, versions_of_task, o2).await, 0);

    sqlx::query("DELETE FROM projects WHERE id = ?")
        .bind(p)
        .execute(&db.pool)
        .await
        .unwrap();
    assert_eq!(count(&db.pool, "SELECT count(*) FROM songs").await, house);
    let vetoes_of_project = "SELECT count(*) FROM song_vetoes WHERE project_id = ?";
    let versions_of_project = "SELECT count(*) FROM song_versions WHERE project_id = ?";
    assert_eq!(count_of(&db.pool, vetoes_of_project, p).await, 0);
    assert_eq!(count_of(&db.pool, versions_of_project, p).await, 0);
    assert_eq!(count_of(&db.pool, vetoes_of_project, q).await, 1);
    assert_eq!(count_of(&db.pool, versions_of_project, q).await, 1);
    assert_eq!(db.song(At::Project(q), OPT).await.unwrap().body, "Kept");
    assert_eq!(
        db.song(At::Project(q), A11Y).await.unwrap().vetoed,
        Some(Layer::Project)
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------------------------
// Gaps the coach reports, and the songs the owner adopts from them.

/// The song a gap proposes in these tests.
const GAP_SONG: &str =
    "Run the project's Crystal specs before saying a change is done, and read their output.";

fn gap_report(kind: GapKind, repeat_of: i64, title: &str) -> GapReport {
    GapReport {
        kind,
        repeat_of,
        title: title.into(),
        song_name: "Crystal specs".into(),
        song_text: GAP_SONG.into(),
    }
}

async fn record(db: &crate::db::Sqlite, p: i64, task: i64, report: &GapReport) -> Option<Recorded> {
    db.record_song_gap(p, "engineering", task, report, 7)
        .await
        .unwrap()
}

async fn gap_row(
    db: &crate::db::Sqlite,
    id: i64,
) -> (i64, String, String, Option<i64>, Option<i64>) {
    sqlx::query_as("SELECT seen, tasks, state, decision_id, song_id FROM song_gaps WHERE id = ?")
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

/// The owner's choice on gap `g`, applied.
async fn choose(db: &crate::db::Sqlite, g: i64, effect: &str, now: i64) -> Applied {
    db.apply_song_choice(g, effect, now).await.unwrap()
}

/// What a choice that changed the library and kept to the chosen option returns.
const CHANGED: Applied = Applied {
    changed: true,
    kept: None,
};

/// A choice that changed the library but kept the song elsewhere, for `why`.
fn kept(why: Kept) -> Applied {
    Applied {
        changed: true,
        kept: Some(why),
    }
}

/// A choice that left the library as it was, because the song cannot move, for `why`.
fn refused(why: Kept) -> Applied {
    Applied {
        changed: false,
        kept: Some(why),
    }
}

/// The effect of a decision's chosen option, if one is chosen.
async fn chosen_effect(db: &crate::db::Sqlite, decision: i64) -> Option<String> {
    sqlx::query_scalar(
        "SELECT o.effect FROM decisions d JOIN decision_options o ON o.id = d.chosen WHERE d.id = ?",
    )
    .bind(decision)
    .fetch_optional(&db.pool)
    .await
    .unwrap()
}

/// A gap of project `p` seen in two orders, so it has a decision: (gap, decision).
async fn proposed_gap(db: &crate::db::Sqlite, p: i64) -> (i64, i64) {
    let first = task(&db.pool, p, None, "First").await;
    let second = task(&db.pool, p, None, "Second").await;
    let g = record(db, p, first, &gap_report(GapKind::New, 0, "No spec run"))
        .await
        .unwrap()
        .gap;
    let r = record(db, p, second, &gap_report(GapKind::Repeat, g, ""))
        .await
        .unwrap();
    (g, r.decision.expect("a decision"))
}

#[tokio::test]
async fn a_gap_becomes_one_decision_when_a_second_order_lacks_the_same_song() {
    use crate::work::DecisionStore;
    let (db, dir) = store("songs-gaps").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    let [t1, t2, t3] = [
        task(&db.pool, p, None, "Tip calculator").await,
        task(&db.pool, p, None, "Rounding").await,
        task(&db.pool, p, None, "Third").await,
    ];
    assert_eq!(record(&db, p, t1, &GapReport::default()).await, None);
    assert_eq!(count(&db.pool, "SELECT count(*) FROM song_gaps").await, 0);

    // One order: a gap, no decision.
    let r = record(&db, p, t1, &gap_report(GapKind::New, 0, "No spec run"))
        .await
        .unwrap();
    assert_eq!(r.decision, None);
    let g = r.gap;
    assert_eq!(
        gap_row(&db, g).await,
        (1, t1.to_string(), "open".into(), None, None)
    );
    assert_eq!(
        db.coach_song_gaps(p, "engineering").await.unwrap(),
        CoachGaps {
            open: vec![(g, "No spec run".to_owned())],
            declined: vec![]
        }
    );
    assert_eq!(
        db.coach_song_gaps(p, "uiux").await.unwrap(),
        CoachGaps::default()
    );
    assert_eq!(
        db.coach_song_gaps(q, "engineering").await.unwrap(),
        CoachGaps::default()
    );

    // The same order again counts once.
    let again = record(&db, p, t1, &gap_report(GapKind::Repeat, g, "")).await;
    assert_eq!(
        again,
        Some(Recorded {
            gap: g,
            decision: None
        })
    );
    assert_eq!(gap_row(&db, g).await.0, 1);
    assert_eq!(count(&db.pool, "SELECT count(*) FROM decisions").await, 0);

    // A second order: the decision, once.
    let r = record(&db, p, t2, &gap_report(GapKind::Repeat, g, ""))
        .await
        .unwrap();
    let did = r.decision.expect("a decision");
    assert_eq!(r.gap, g);
    assert_eq!(
        gap_row(&db, g).await,
        (2, format!("{t1} {t2}"), "proposed".into(), Some(did), None)
    );
    let (drafting, draft): (bool, String) =
        sqlx::query_as("SELECT drafting, draft FROM decisions WHERE id = ?")
            .bind(did)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert!(drafting, "the lead writes it before the owner sees it");
    let draft: crate::drafts::DecisionDraft = serde_json::from_str(&draft).unwrap();
    assert_eq!(draft.task_id, t2);
    assert_eq!(draft.effects(), crate::work::SONG_EFFECTS);
    sqlx::query("UPDATE decisions SET drafting = 0 WHERE id = ?")
        .bind(did)
        .execute(&db.pool)
        .await
        .unwrap();
    let d = db.decision(did).await.unwrap().unwrap();
    assert_eq!((d.asked_by.as_str(), d.kind.as_str()), ("coach", "process"));
    assert_eq!(
        d.options
            .iter()
            .map(|o| o.effect.as_str())
            .collect::<Vec<_>>(),
        crate::work::SONG_EFFECTS
    );
    assert_eq!(
        d.options.iter().map(|o| o.recommended).collect::<Vec<_>>(),
        [true, false, false]
    );
    for said in [
        "Silbo",
        "No spec run",
        GAP_SONG,
        "«Tip calculator»",
        "«Rounding»",
        "2 work orders",
    ] {
        assert!(d.context.contains(said), "{said}: {}", d.context);
    }
    assert_eq!(db.song_gap_of(did).await.unwrap().map(|x| x.id), Some(g));
    assert_eq!(db.song_gap_of(did + 1).await.unwrap(), None);

    // A third order records nothing once the question is asked; a proposed gap is still offered to the coach, so
    // that it reports a repeat rather than a new gap.
    assert_eq!(
        record(&db, p, t3, &gap_report(GapKind::Repeat, g, "")).await,
        None
    );
    assert_eq!(
        gap_row(&db, g).await,
        (2, format!("{t1} {t2}"), "proposed".into(), Some(did), None)
    );
    assert_eq!(count(&db.pool, "SELECT count(*) FROM decisions").await, 1);
    assert_eq!(
        db.coach_song_gaps(p, "engineering").await.unwrap().open,
        [(g, "No spec run".to_owned())]
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_repeat_of_a_gap_unknown_here_is_a_new_gap_and_of_an_answered_one_records_nothing() {
    let (db, dir) = store("songs-gap-repeat").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    let t = task(&db.pool, p, None, "One").await;
    let tq = task(&db.pool, q, None, "Theirs").await;
    let theirs = record(&db, q, tq, &gap_report(GapKind::New, 0, "Theirs"))
        .await
        .unwrap()
        .gap;
    let design = db
        .record_song_gap(p, "uiux", t, &gap_report(GapKind::New, 0, "Design"), 7)
        .await
        .unwrap()
        .unwrap()
        .gap;
    // Unknown, of another project, of another department, or with no id at all.
    for (repeat_of, title) in [
        (9999, "Unknown"),
        (theirs, "Other project"),
        (design, "Other department"),
        (0, "No id"),
    ] {
        let r = record(&db, p, t, &gap_report(GapKind::Repeat, repeat_of, title))
            .await
            .unwrap();
        assert!(![theirs, design].contains(&r.gap), "{title}");
        assert_eq!(gap_row(&db, r.gap).await.0, 1, "{title}");
    }
    assert_eq!(gap_row(&db, theirs).await.0, 1);
    assert_eq!(gap_row(&db, design).await.0, 1);
    assert_eq!(
        db.coach_song_gaps(p, "engineering")
            .await
            .unwrap()
            .open
            .len(),
        4
    );

    // A declined gap is answered: the coach sees its title among the declined ones, and a repeat records nothing.
    let (g, _) = proposed_gap(&db, p).await;
    assert_eq!(
        db.apply_song_choice(g, "drop_song", 8).await.unwrap(),
        Applied::default()
    );
    assert_eq!(gap_row(&db, g).await.2, "declined");
    let gaps = db.coach_song_gaps(p, "engineering").await.unwrap();
    assert_eq!(gaps.declined, ["No spec run"]);
    assert!(gaps.open.iter().all(|(id, _)| *id != g));
    let before = count(&db.pool, "SELECT count(*) FROM song_gaps").await;
    assert_eq!(
        record(&db, p, t, &gap_report(GapKind::Repeat, g, "Again")).await,
        None
    );
    assert_eq!(gap_row(&db, g).await.0, 2);
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM song_gaps").await,
        before
    );

    // So does a repeat of an adopted gap.
    let (adopted, _) = proposed_gap(&db, p).await;
    db.apply_song_choice(adopted, "add_song_project", 9)
        .await
        .unwrap();
    assert_eq!(
        record(&db, p, t, &gap_report(GapKind::Repeat, adopted, "Again")).await,
        None
    );
    assert_eq!(gap_row(&db, adopted).await.0, 2);
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_gap_without_a_title_name_or_text_or_with_private_data_is_refused() {
    let (db, dir) = store("songs-gap-refused").await;
    let p = project(&db.pool, "Gaps").await;
    let t = task(&db.pool, p, None, "One").await;
    let path = format!("C:{0}Users{0}someone{0}build", '\\');
    let cases = [
        (
            GapReport {
                title: " ".into(),
                ..gap_report(GapKind::New, 0, "")
            },
            "title",
        ),
        (
            GapReport {
                song_name: "".into(),
                ..gap_report(GapKind::New, 0, "x")
            },
            "name",
        ),
        (
            GapReport {
                song_text: " ".into(),
                ..gap_report(GapKind::New, 0, "x")
            },
            "body",
        ),
        (
            GapReport {
                song_text: "b".repeat(BODY_MAX + 1),
                ..gap_report(GapKind::New, 0, "x")
            },
            "body",
        ),
        (
            GapReport {
                song_text: format!("Build in {path} first."),
                ..gap_report(GapKind::New, 0, "x")
            },
            "body",
        ),
        (
            gap_report(GapKind::New, 0, &format!("Builds in {path}")),
            "title",
        ),
    ];
    for (report, field) in cases {
        assert!(
            murmuria_lookout::scan_text("x", &path)
                .iter()
                .any(|f| f.rule == murmuria_lookout::Rule::PersonalPath)
        );
        match db.record_song_gap(p, "engineering", t, &report, 7).await {
            Err(SongError::Invalid(f)) => assert_eq!(f, field),
            other => panic!("{field}: {other:?}"),
        }
    }
    assert_eq!(count(&db.pool, "SELECT count(*) FROM song_gaps").await, 0);
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_owners_choice_puts_a_gaps_song_in_the_projects_library_or_leaves_it_out() {
    let (db, dir) = store("songs-gap-choice").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    let o = order(&db.pool, p, "engineering.crystal_specs").await;
    let songs = count(&db.pool, "SELECT count(*) FROM songs").await;
    let (g, did) = proposed_gap(&db, p).await;
    // No option, or one that is not the library's, applies nothing.
    for effect in ["", "keep_work"] {
        assert_eq!(choose(&db, g, effect, 8).await, Applied::default());
    }
    assert_eq!(gap_row(&db, g).await.2, "proposed");
    assert!(matches!(
        db.apply_song_choice(9999, "drop_song", 8).await,
        Err(SongError::NotFound)
    ));

    // Not now: no song.
    assert_eq!(choose(&db, g, "drop_song", 8).await, Applied::default());
    assert_eq!(gap_row(&db, g).await.2, "declined");
    assert_eq!(count(&db.pool, "SELECT count(*) FROM songs").await, songs);

    // The owner changes the answer to this project: the song is Silbo's, in the project, and its orders carry it.
    assert_eq!(choose(&db, g, "add_song_project", 9).await, CHANGED);
    let (_, _, state, _, song) = gap_row(&db, g).await;
    assert_eq!(state, "adopted");
    let picked = db.head_songs(p).await.unwrap();
    let s = picked
        .iter()
        .find(|s| Some(s.id) == song)
        .expect("a head can pick it");
    assert_eq!(
        (s.reference.as_str(), s.name.as_str(), s.body.as_str()),
        ("engineering.crystal_specs", "Crystal specs", GAP_SONG)
    );
    assert_eq!(
        (s.custom, s.origin, s.layer, s.version),
        (true, Author::Silbo, Layer::Project, 1)
    );
    let line = db.song_line(At::Project(p), &s.reference).await.unwrap();
    assert_eq!(
        (line[0].author, line[0].note.as_str()),
        (
            Author::Silbo,
            format!("Proposed by Silbo in decision {did}").as_str()
        )
    );
    assert_eq!(
        refs(&db.order_songs(o).await.unwrap()),
        ["engineering.crystal_specs"]
    );
    assert!(
        db.head_songs(q)
            .await
            .unwrap()
            .iter()
            .all(|x| Some(x.id) != song)
    );
    // The same answer again leaves the library as it is.
    assert_eq!(
        choose(&db, g, "add_song_project", 10).await,
        Applied::default()
    );
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM songs").await,
        songs + 1
    );

    // Left out after it was added: vetoed for the project, and back when the owner adds it again.
    assert_eq!(choose(&db, g, "drop_song", 11).await, CHANGED);
    assert_eq!(gap_row(&db, g).await.2, "declined");
    assert!(
        db.head_songs(p)
            .await
            .unwrap()
            .iter()
            .all(|x| Some(x.id) != song)
    );
    assert!(db.order_songs(o).await.unwrap().is_empty());
    assert_eq!(choose(&db, g, "drop_song", 11).await, Applied::default());
    assert_eq!(choose(&db, g, "add_song_project", 12).await, CHANGED);
    assert_eq!(gap_row(&db, g).await.2, "adopted");
    assert!(
        db.head_songs(p)
            .await
            .unwrap()
            .iter()
            .any(|x| Some(x.id) == song)
    );
    assert_eq!(count(&db.pool, "SELECT count(*) FROM song_vetoes").await, 0);
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM songs").await,
        songs + 1
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_gaps_song_for_every_project_joins_the_house_and_a_taken_name_gets_a_number() {
    let (db, dir) = store("songs-gap-global").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    db.add_song(
        None,
        new_song("engineering", "Crystal specs", "The house's."),
        Author::Owner,
    )
    .await
    .unwrap();
    let (g, _) = proposed_gap(&db, p).await;
    assert_eq!(choose(&db, g, "add_song_global", 9).await, CHANGED);
    let song = gap_row(&db, g).await.4;
    for at in [p, q] {
        let s = db
            .head_songs(at)
            .await
            .unwrap()
            .into_iter()
            .find(|s| Some(s.id) == song)
            .expect("every project sees it");
        assert_eq!(
            (
                s.name.as_str(),
                s.reference.as_str(),
                s.custom,
                s.layer,
                s.origin
            ),
            (
                "Crystal specs 2",
                "engineering.crystal_specs_2",
                false,
                Layer::Global,
                Author::Silbo
            )
        );
    }

    // A project's own department has no house layer: its song stays in the project.
    sqlx::query(
        "INSERT INTO departments(project_id, key, area, position, name, head, activation, created_at)
         VALUES (?, 'localisation', 'create', 9, 'Localisation', 'Lu', 'on_demand', 0)",
    )
    .bind(p)
    .execute(&db.pool)
    .await
    .unwrap();
    let [t1, t2] = [
        task(&db.pool, p, None, "A").await,
        task(&db.pool, p, None, "B").await,
    ];
    let report = |kind, repeat_of| gap_report(kind, repeat_of, "Plural forms");
    let own = db
        .record_song_gap(p, "localisation", t1, &report(GapKind::New, 0), 7)
        .await
        .unwrap()
        .unwrap()
        .gap;
    let r = db
        .record_song_gap(p, "localisation", t2, &report(GapKind::Repeat, own), 7)
        .await
        .unwrap()
        .unwrap();
    let did = r.decision.expect("a decision");
    assert_eq!(
        choose(&db, own, "add_song_global", 9).await,
        kept(Kept::Own)
    );
    assert_eq!(
        chosen_effect(&db, did).await.as_deref(),
        Some("add_song_project")
    );
    let song = gap_row(&db, own).await.4;
    let s = db
        .head_songs(p)
        .await
        .unwrap()
        .into_iter()
        .find(|s| Some(s.id) == song)
        .unwrap();
    assert_eq!(
        (s.reference.as_str(), s.layer, s.custom),
        ("localisation.crystal_specs", Layer::Project, true)
    );
    assert!(
        db.head_songs(q)
            .await
            .unwrap()
            .iter()
            .all(|x| Some(x.id) != song)
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The song of a gap as project `at` sees it: (version, body, layer), or None when it does not see it.
async fn seen_as(
    db: &crate::db::Sqlite,
    at: i64,
    song: Option<i64>,
) -> Option<(i64, String, Layer)> {
    db.head_songs(at)
        .await
        .unwrap()
        .into_iter()
        .find(|s| Some(s.id) == song)
        .map(|s| (s.version, s.body, s.layer))
}

/// The version numbers of a song's line at `at`, newest first.
async fn line_of(db: &crate::db::Sqlite, at: At, reference: &str) -> Vec<i64> {
    db.song_line(at, reference)
        .await
        .unwrap()
        .iter()
        .map(|v| v.version)
        .collect()
}

#[tokio::test]
async fn a_changed_answer_moves_a_gaps_song_between_the_layers_and_keeps_the_text_the_project_read()
{
    let (db, dir) = store("songs-gap-move").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    let reference = "engineering.crystal_specs";
    let (g, did) = proposed_gap(&db, p).await;
    assert_eq!(choose(&db, g, "add_song_project", 8).await, CHANGED);
    let song = gap_row(&db, g).await.4;
    db.write_song(At::Project(p), reference, "Second", "", Author::Owner)
        .await
        .unwrap();

    // To every project: the project's line becomes the house's, with its text.
    assert_eq!(choose(&db, g, "add_song_global", 9).await, CHANGED);
    for at in [p, q] {
        assert_eq!(
            seen_as(&db, at, song).await,
            Some((2, "Second".into(), Layer::Global))
        );
    }
    assert_eq!(line_of(&db, At::Global, reference).await, [2, 1]);
    assert_eq!(
        chosen_effect(&db, did).await,
        None,
        "the owner's choice stays"
    );

    // Back to this project when it read the house's text: the house's versions come last.
    db.write_song(At::Global, reference, "Third", "", Author::Owner)
        .await
        .unwrap();
    db.write_song(At::Project(p), reference, "Mine", "", Author::Owner)
        .await
        .unwrap();
    db.inherit_song(At::Project(p), reference, "", Author::Owner)
        .await
        .unwrap();
    assert_eq!(choose(&db, g, "add_song_project", 10).await, CHANGED);
    assert_eq!(seen_as(&db, q, song).await, None);
    assert_eq!(
        seen_as(&db, p, song).await,
        Some((5, "Third".into(), Layer::Project))
    );
    assert_eq!(
        line_of(&db, At::Project(p), reference).await,
        [5, 4, 3, 2, 1]
    );
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM song_versions WHERE project_id IS NULL AND song_id IN (SELECT song_id FROM song_gaps)").await,
        0
    );

    // Up again, then down when the project read its own text: the project's versions come last.
    assert_eq!(choose(&db, g, "add_song_global", 11).await, CHANGED);
    assert_eq!(line_of(&db, At::Global, reference).await, [5, 4, 3, 2, 1]);
    db.write_song(At::Project(p), reference, "Own again", "", Author::Owner)
        .await
        .unwrap();
    assert_eq!(choose(&db, g, "add_song_project", 12).await, CHANGED);
    assert_eq!(
        seen_as(&db, p, song).await,
        Some((6, "Own again".into(), Layer::Project))
    );
    assert_eq!(
        line_of(&db, At::Project(p), reference).await,
        [6, 5, 4, 3, 2, 1]
    );

    // Not now, after every project: the song leaves the house and is vetoed for this project.
    assert_eq!(choose(&db, g, "add_song_global", 13).await, CHANGED);
    assert_eq!(choose(&db, g, "drop_song", 14).await, CHANGED);
    assert_eq!(seen_as(&db, q, song).await, None);
    assert_eq!(seen_as(&db, p, song).await, None);
    assert_eq!(gap_row(&db, g).await.2, "declined");
    assert_eq!(
        count(
            &db.pool,
            "SELECT count(*) FROM songs WHERE project_id IS NULL AND name = 'Crystal specs'"
        )
        .await,
        0
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_gaps_song_that_cannot_move_stays_says_why_and_the_option_where_it_is_becomes_the_chosen_one()
 {
    let (db, dir) = store("songs-gap-kept").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    let r = project(&db.pool, "Third").await;

    // Used by another project's work order: it stays in every project.
    let (g, did) = proposed_gap(&db, p).await;
    assert_eq!(choose(&db, g, "add_song_global", 8).await, CHANGED);
    let song = gap_row(&db, g).await.4;
    order(&db.pool, q, "engineering.crystal_specs").await;
    assert_eq!(
        choose(&db, g, "add_song_project", 9).await,
        refused(Kept::Used)
    );
    assert_eq!(
        chosen_effect(&db, did).await.as_deref(),
        Some("add_song_global")
    );
    assert_eq!(
        seen_as(&db, q, song).await.map(|s| s.2),
        Some(Layer::Global)
    );
    // Not now leaves it in the others, and out of this project.
    assert_eq!(choose(&db, g, "drop_song", 10).await, kept(Kept::Elsewhere));
    assert_eq!(seen_as(&db, p, song).await, None);
    assert_eq!(
        seen_as(&db, q, song).await.map(|s| s.2),
        Some(Layer::Global)
    );
    // Added back: the veto goes, and it is in every project again.
    assert_eq!(choose(&db, g, "add_song_global", 11).await, CHANGED);
    assert_eq!(
        seen_as(&db, p, song).await.map(|s| s.2),
        Some(Layer::Global)
    );

    // Used by another project's own text: it stays too.
    let (h, _) = proposed_gap(&db, p).await;
    assert_eq!(choose(&db, h, "add_song_global", 12).await, CHANGED);
    let other = gap_row(&db, h).await.4;
    db.write_song(
        At::Project(r),
        "engineering.crystal_specs_2",
        "Theirs",
        "",
        Author::Owner,
    )
    .await
    .unwrap();
    assert_eq!(
        choose(&db, h, "add_song_project", 13).await,
        refused(Kept::Used)
    );
    assert_eq!(
        seen_as(&db, r, other).await.map(|s| s.1),
        Some("Theirs".into())
    );

    // Every project, when another project has its own song of that name: it stays in this one.
    let s = project(&db.pool, "Fourth").await;
    db.add_song(
        Some(q),
        new_song("engineering", "Plural forms", "Theirs."),
        Author::Owner,
    )
    .await
    .unwrap();
    let [t1, t2] = [
        task(&db.pool, s, None, "A").await,
        task(&db.pool, s, None, "B").await,
    ];
    let report = |kind, repeat_of| GapReport {
        song_name: "Plural forms".into(),
        ..gap_report(kind, repeat_of, "Plurals")
    };
    let c = record(&db, s, t1, &report(GapKind::New, 0))
        .await
        .unwrap()
        .gap;
    let clash = record(&db, s, t2, &report(GapKind::Repeat, c))
        .await
        .unwrap()
        .decision
        .unwrap();
    assert_eq!(choose(&db, c, "add_song_project", 14).await, CHANGED);
    let mine = gap_row(&db, c).await.4;
    assert_eq!(
        choose(&db, c, "add_song_global", 15).await,
        refused(Kept::Clash)
    );
    assert_eq!(
        chosen_effect(&db, clash).await.as_deref(),
        Some("add_song_project")
    );
    assert_eq!(
        seen_as(&db, s, mine).await.map(|s| s.2),
        Some(Layer::Project)
    );
    assert_eq!(seen_as(&db, r, mine).await, None);
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_coach_is_offered_a_departments_pickable_song_names_without_vetoed_or_other_projects_songs()
 {
    let (db, dir) = store("songs-pickable").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    db.add_song(
        Some(p),
        new_song("engineering", "Mine", "Ours."),
        Author::Owner,
    )
    .await
    .unwrap();
    db.add_song(
        Some(q),
        new_song("engineering", "Theirs", "Theirs."),
        Author::Owner,
    )
    .await
    .unwrap();
    db.veto_song(At::Project(p), OPT, true).await.unwrap();
    let names = db.pickable_song_names(p, "engineering").await.unwrap();
    let heads: Vec<(String, String)> = db
        .head_songs(p)
        .await
        .unwrap()
        .into_iter()
        .filter(|s| s.reference.starts_with("engineering."))
        .map(|s| (s.reference, s.name))
        .collect();
    assert_eq!(names, heads, "the names a head could pick, in its order");
    assert!(
        names
            .iter()
            .any(|(r, n)| r == "engineering.mine" && n == "Mine")
    );
    assert!(names.iter().any(|(r, _)| r == CLEAN));
    assert!(
        names
            .iter()
            .all(|(r, _)| r != OPT && r != "engineering.theirs")
    );
    assert!(
        db.pickable_song_names(p, "nowhere")
            .await
            .unwrap()
            .is_empty()
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_coach_sees_the_proposed_gaps_first_then_the_newest_open_ones_and_the_newest_declined_titles()
 {
    let (db, dir) = store("songs-coach-gaps").await;
    let p = project(&db.pool, "Gaps").await;
    let q = project(&db.pool, "Other").await;
    let gap = |project: i64, department: &'static str, title: String, state: &'static str| {
        let pool = db.pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO song_gaps(project_id, department, title, name, body, seen, tasks, state, created_at,
                   updated_at)
                 VALUES (?, ?, ?, 'n', 'b', 1, '1', ?, 0, 0) RETURNING id",
            )
            .bind(project)
            .bind(department)
            .bind(title)
            .bind(state)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let proposed = gap(p, "engineering", "Proposed".into(), "proposed").await;
    let mut open = Vec::new();
    for n in 0..GAPS_IN_PROMPT + 3 {
        open.push((
            gap(p, "engineering", format!("Open {n}"), "open").await,
            format!("Open {n}"),
        ));
    }
    let mut declined = Vec::new();
    for n in 0..DECLINED_IN_PROMPT + 2 {
        gap(p, "engineering", format!("Declined {n}"), "declined").await;
        declined.push(format!("Declined {n}"));
    }
    gap(p, "engineering", "Adopted".into(), "adopted").await;
    gap(p, "uiux", "Elsewhere".into(), "open").await;
    gap(q, "engineering", "Theirs".into(), "declined").await;
    let shown = db.coach_song_gaps(p, "engineering").await.unwrap();
    let newest_open = &open[open.len() - (GAPS_IN_PROMPT as usize - 1)..];
    let mut want = vec![(proposed, "Proposed".to_owned())];
    want.extend_from_slice(newest_open);
    assert_eq!(shown.open, want);
    assert_eq!(
        shown.declined,
        &declined[declined.len() - DECLINED_IN_PROMPT as usize..]
    );
    db.pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}
