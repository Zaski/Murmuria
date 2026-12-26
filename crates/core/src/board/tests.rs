//! The board's storage: the checks of the table, the deliveries a finished piece hands on and what a piece and a
//! project read.

use sqlx::SqlitePool;

use super::store::{BoardStore, NewPost, insert_post, post_deliveries};
use crate::db::tests::store;

async fn project(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO projects(name, created_at, updated_at) VALUES ('Board', 0, 0) RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn request(pool: &SqlitePool, project: i64, number: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO requests(project_id, number, title, owner_title, original, created_at)
         VALUES (?, ?, 'Request', 'Request', 'Do it', 0) RETURNING id",
    )
    .bind(project)
    .bind(number)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A task of a department: a piece, or an order when it has a parent.
async fn task(
    pool: &SqlitePool,
    project: i64,
    parent: Option<i64>,
    department: &str,
    title: &str,
    outcome: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO tasks(project_id, parent_id, title, department, outcome, state, created_at, updated_at,
                           state_changed_at)
         VALUES (?, ?, ?, ?, ?, 'done', 0, 0, 0) RETURNING id",
    )
    .bind(project)
    .bind(parent)
    .bind(title)
    .bind(department)
    .bind(outcome)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn depends(pool: &SqlitePool, task: i64, on: i64) {
    sqlx::query("INSERT INTO task_dependencies(task_id, depends_on) VALUES (?, ?)")
        .bind(task)
        .bind(on)
        .execute(pool)
        .await
        .unwrap();
}

/// An order of a piece, with the delivery of a report order.
async fn order(
    pool: &SqlitePool,
    piece: i64,
    batch: i64,
    position: i64,
    delivers: &str,
    delivery: &str,
) {
    let project: i64 = sqlx::query_scalar("SELECT project_id FROM tasks WHERE id = ?")
        .bind(piece)
        .fetch_one(pool)
        .await
        .unwrap();
    let id = task(
        pool,
        project,
        Some(piece),
        "engineering",
        &format!("Order {position}"),
        "",
    )
    .await;
    sqlx::query(
        "INSERT INTO work_orders(task_id, piece_id, batch, position, specialty, starlings, formation, rounds,
                                 model, effort, location, delivers, delivery, created_at)
         VALUES (?, ?, ?, ?, 'implementation', 1, 'solo', 3, 'sonnet', 'auto', 'remote', ?, ?, 0)",
    )
    .bind(id)
    .bind(piece)
    .bind(batch)
    .bind(position)
    .bind(delivers)
    .bind(delivery)
    .execute(pool)
    .await
    .unwrap();
}

fn post<'a>(project: i64, kind: &'a str, from: &'a str, to: &'a str, body: &'a str) -> NewPost<'a> {
    NewPost {
        project_id: project,
        request_id: None,
        kind,
        from_department: from,
        to_department: to,
        from_piece: None,
        for_piece: None,
        reply_to: None,
        title: "Title",
        body,
        done_when: "",
        created_at: 1,
    }
}

async fn insert(pool: &SqlitePool, p: &NewPost<'_>) -> Result<i64, sqlx::Error> {
    let mut conn = pool.acquire().await.unwrap();
    insert_post(&mut conn, p).await
}

async fn deliver(pool: &SqlitePool, piece: i64) -> Vec<i64> {
    let mut conn = pool.acquire().await.unwrap();
    post_deliveries(&mut conn, piece, 5).await.unwrap()
}

#[tokio::test]
async fn the_table_refuses_an_ask_to_the_same_department_and_an_empty_body() {
    let (st, _dir) = store("board-checks").await;
    let project = project(&st.pool).await;
    assert!(
        insert(&st.pool, &post(project, "ask", "uiux", "uiux", "Please"))
            .await
            .is_err()
    );
    assert!(
        insert(
            &st.pool,
            &post(project, "ask", "uiux", "engineering", "   ")
        )
        .await
        .is_err()
    );
    assert!(
        insert(&st.pool, &post(project, "ask", "", "engineering", "Please"))
            .await
            .is_err()
    );
    assert!(
        insert(
            &st.pool,
            &post(project, "note", "uiux", "engineering", "Please")
        )
        .await
        .is_err()
    );
    // A delivery inside a department is allowed.
    assert!(
        insert(&st.pool, &post(project, "delivery", "uiux", "uiux", "Done"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn insert_post_round_trips() {
    let (st, _dir) = store("board-insert").await;
    let project = project(&st.pool).await;
    let from = task(&st.pool, project, None, "uiux", "Mockup", "").await;
    let new = NewPost {
        from_piece: Some(from),
        title: "Need an endpoint",
        done_when: "It answers",
        ..post(project, "ask", "uiux", "engineering", "A list endpoint")
    };
    let id = insert(&st.pool, &new).await.unwrap();
    let posts = st.posts_for_piece(from).await.unwrap();
    assert_eq!(posts.len(), 1);
    let p = &posts[0];
    assert_eq!(p.id, id);
    assert_eq!(p.kind, "ask");
    assert_eq!(p.from_department, "uiux");
    assert_eq!(p.to_department, "engineering");
    assert_eq!(p.from_piece.as_ref().map(|r| r.id), Some(from));
    assert_eq!(p.for_piece, None);
    assert_eq!(p.title, "Need an endpoint");
    assert_eq!(p.body, "A list endpoint");
    assert_eq!(p.done_when, "It answers");
    assert!(p.created_at > 0);
}

#[tokio::test]
async fn a_finished_piece_posts_one_delivery_to_each_waiting_piece_and_answers_its_ask() {
    let (st, _dir) = store("board-deliveries").await;
    let pool = &st.pool;
    let project = project(pool).await;
    let api = task(
        pool,
        project,
        None,
        "engineering",
        "Endpoint",
        "The endpoint lists items",
    )
    .await;
    let screen = task(pool, project, None, "uiux", "Screen", "").await;
    let docs = task(pool, project, None, "docs", "Guide", "").await;
    depends(pool, screen, api).await;
    depends(pool, docs, api).await;
    // An order of another piece that waits for the piece is not addressed.
    let other = task(pool, project, None, "engineering", "Other", "").await;
    let child = task(pool, project, Some(other), "engineering", "Child order", "").await;
    depends(pool, child, api).await;
    order(pool, api, 1, 1, "report", "Old report").await;
    order(pool, api, 2, 1, "report", "GET /items returns a list").await;
    order(pool, api, 2, 2, "change", "").await;
    order(pool, api, 2, 3, "report", "").await;
    let ask = insert(
        pool,
        &NewPost {
            from_piece: Some(screen),
            for_piece: Some(api),
            ..post(project, "ask", "uiux", "engineering", "I need a list")
        },
    )
    .await
    .unwrap();

    let ids = deliver(pool, api).await;
    assert_eq!(ids.len(), 2);
    let to_screen = st.posts_for_piece(screen).await.unwrap();
    let delivery = to_screen.iter().find(|p| p.kind == "delivery").unwrap();
    assert_eq!(delivery.from_department, "engineering");
    assert_eq!(delivery.to_department, "uiux");
    assert_eq!(delivery.from_piece.as_ref().map(|r| r.id), Some(api));
    assert_eq!(delivery.for_piece.as_ref().map(|r| r.id), Some(screen));
    assert_eq!(delivery.reply_to, Some(ask));
    assert_eq!(delivery.title, "Endpoint");
    assert_eq!(delivery.created_at, 5);
    assert_eq!(
        delivery.body,
        format!("The endpoint lists items\nW-{api}.1 Order 1: GET /items returns a list")
    );
    let to_docs = st.posts_for_piece(docs).await.unwrap();
    assert_eq!(to_docs.len(), 1);
    assert_eq!(to_docs[0].reply_to, None);
    assert!(st.posts_for_piece(child).await.unwrap().is_empty());
}

#[tokio::test]
async fn post_deliveries_is_idempotent_and_skips_a_piece_with_nothing_to_hand_over() {
    let (st, _dir) = store("board-idempotent").await;
    let pool = &st.pool;
    let project = project(pool).await;
    let api = task(pool, project, None, "engineering", "Endpoint", "Done").await;
    let screen = task(pool, project, None, "uiux", "Screen", "").await;
    depends(pool, screen, api).await;
    assert_eq!(deliver(pool, api).await.len(), 1);
    assert!(deliver(pool, api).await.is_empty());
    assert_eq!(st.posts_for_piece(screen).await.unwrap().len(), 1);

    let quiet = task(pool, project, None, "engineering", "Quiet", "  ").await;
    depends(pool, screen, quiet).await;
    assert!(deliver(pool, quiet).await.is_empty());
}

#[tokio::test]
async fn a_piece_reads_what_is_addressed_to_it_and_what_it_asked_never_other_posts() {
    let (st, _dir) = store("board-for-piece").await;
    let pool = &st.pool;
    let project = project(pool).await;
    let a = task(pool, project, None, "uiux", "A", "").await;
    let b = task(pool, project, None, "engineering", "B", "").await;
    let c = task(pool, project, None, "docs", "C", "").await;
    let a_asks_b = insert(
        pool,
        &NewPost {
            from_piece: Some(a),
            for_piece: Some(b),
            ..post(project, "ask", "uiux", "engineering", "A to B")
        },
    )
    .await
    .unwrap();
    let c_asks_a = insert(
        pool,
        &NewPost {
            from_piece: Some(c),
            for_piece: Some(a),
            ..post(project, "ask", "docs", "uiux", "C to A")
        },
    )
    .await
    .unwrap();
    let b_to_c = insert(
        pool,
        &NewPost {
            from_piece: Some(b),
            for_piece: Some(c),
            ..post(project, "ask", "engineering", "docs", "B to C")
        },
    )
    .await
    .unwrap();
    // A delivery a piece wrote to another is not something it asked.
    let a_delivers_c = insert(
        pool,
        &NewPost {
            from_piece: Some(a),
            for_piece: Some(c),
            ..post(project, "delivery", "uiux", "docs", "A to C")
        },
    )
    .await
    .unwrap();
    let ids = |posts: Vec<super::BoardPostView>| posts.iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(
        ids(st.posts_for_piece(a).await.unwrap()),
        vec![a_asks_b, c_asks_a]
    );
    assert_eq!(
        ids(st.posts_for_piece(b).await.unwrap()),
        vec![a_asks_b, b_to_c]
    );
    assert_eq!(
        ids(st.posts_for_piece(c).await.unwrap()),
        vec![c_asks_a, b_to_c, a_delivers_c]
    );
}

#[tokio::test]
async fn the_project_board_fills_names_heads_pieces_and_the_request_number() {
    let (st, _dir) = store("board-project").await;
    let pool = &st.pool;
    let project = project(pool).await;
    let other = project_two(pool).await;
    let request = request(pool, project, 7).await;
    let from = task(pool, project, None, "uiux", "Screen", "").await;
    let to = task(pool, project, None, "engineering", "Endpoint", "").await;
    let first = insert(
        pool,
        &NewPost {
            request_id: Some(request),
            from_piece: Some(from),
            for_piece: Some(to),
            title: "List",
            done_when: "It lists",
            ..post(project, "ask", "uiux", "engineering", "I need a list")
        },
    )
    .await
    .unwrap();
    let second = insert(
        pool,
        &post(project, "delivery", "engineering", "gone", "No piece"),
    )
    .await
    .unwrap();
    insert(
        pool,
        &post(other, "delivery", "uiux", "engineering", "Another project"),
    )
    .await
    .unwrap();
    // The project's own row of a department wins over the house's.
    sqlx::query(
        "INSERT INTO departments(project_id, key, area, position, name, head, activation, created_at)
         VALUES (?, 'engineering', 'create', 2, 'Our engineering', 'Ada', 'on_demand', 0)",
    )
    .bind(project)
    .execute(pool)
    .await
    .unwrap();

    let board = st.project_board(project).await.unwrap();
    assert_eq!(
        board.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![second, first]
    );
    let ask = &board[1];
    assert_eq!(ask.from_name, "UI/UX");
    assert_eq!(ask.from_head, "Clic");
    assert_eq!(ask.to_name, "Our engineering");
    assert_eq!(ask.to_head, "Ada");
    let from_piece = ask.from_piece.as_ref().unwrap();
    assert_eq!(
        (
            from_piece.id,
            from_piece.title.as_str(),
            from_piece.state.as_str()
        ),
        (from, "Screen", "done")
    );
    assert_eq!(ask.for_piece.as_ref().unwrap().id, to);
    assert_eq!(ask.request_number, Some(7));
    assert_eq!(ask.title, "List");
    assert_eq!(ask.done_when, "It lists");
    let lonely = &board[0];
    assert_eq!(lonely.from_name, "Our engineering");
    assert_eq!((lonely.to_name.as_str(), lonely.to_head.as_str()), ("", ""));
    assert!(
        lonely.from_piece.is_none()
            && lonely.for_piece.is_none()
            && lonely.request_number.is_none()
    );
}

#[tokio::test]
async fn the_project_board_holds_the_newest_two_hundred() {
    let (st, _dir) = store("board-limit").await;
    let project = project(&st.pool).await;
    for _ in 0..205 {
        insert(
            &st.pool,
            &post(project, "delivery", "uiux", "engineering", "Done"),
        )
        .await
        .unwrap();
    }
    let board = st.project_board(project).await.unwrap();
    assert_eq!(board.len(), 200);
    assert!(board.windows(2).all(|w| w[0].id > w[1].id));
}

async fn project_two(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO projects(name, created_at, updated_at) VALUES ('Other', 0, 0) RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The delivery posts a piece gave, newest last.
async fn deliveries_from(pool: &SqlitePool, piece: i64) -> Vec<(i64, String)> {
    sqlx::query_as("SELECT for_piece, body FROM board_posts WHERE from_piece = ? AND kind = 'delivery' ORDER BY id")
        .bind(piece)
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_piece_that_settles_to_done_posts_its_delivery_once_whichever_way_it_settles() {
    use crate::pipeline::{PipelineStore, TaskPatch};
    use crate::work::WorkStore;
    let (st, _dir) = store("board-settle").await;
    let project = project(&st.pool).await;
    let first = task(
        &st.pool,
        project,
        None,
        "engineering",
        "API",
        "W-1.1 API: built",
    )
    .await;
    let second = task(
        &st.pool,
        project,
        None,
        "uiux",
        "Screen",
        "W-2.1 Screen: drawn",
    )
    .await;
    let waits = task(&st.pool, project, None, "uiux", "Waits", "").await;
    depends(&st.pool, waits, first).await;
    depends(&st.pool, waits, second).await;
    sqlx::query("UPDATE tasks SET state = 'working'")
        .execute(&st.pool)
        .await
        .unwrap();

    // A state that is not done posts nothing.
    st.patch_task(
        first,
        TaskPatch {
            state: Some("blocked".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(deliveries_from(&st.pool, first).await.is_empty());
    // The pipeline settles it, and settles it again after integration: one post.
    for _ in 0..2 {
        st.patch_task(
            first,
            TaskPatch {
                state: Some("done".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    assert_eq!(
        deliveries_from(&st.pool, first).await,
        [(waits, "W-1.1 API: built".to_owned())]
    );
    // The owner marks a piece done by hand: it posts too.
    st.set_task_state(second, "done").await.unwrap();
    st.set_task_state(second, "done").await.unwrap();
    assert_eq!(
        deliveries_from(&st.pool, second).await,
        [(waits, "W-2.1 Screen: drawn".to_owned())]
    );
}

#[tokio::test]
async fn a_piece_that_names_no_department_hands_on_and_is_handed_to_as_the_default_one() {
    let (st, _dir) = store("board-no-department").await;
    let pool = &st.pool;
    let project = project(pool).await;
    let api = task(pool, project, None, "", "Endpoint", "Done").await;
    let screen = task(pool, project, None, "uiux", "Screen", "").await;
    let after = task(pool, project, None, "", "After", "").await;
    depends(pool, screen, api).await;
    depends(pool, after, api).await;
    assert_eq!(deliver(pool, api).await.len(), 2);
    let to: Vec<(String, String)> = sqlx::query_as(
        "SELECT from_department, to_department FROM board_posts WHERE from_piece = ? ORDER BY for_piece",
    )
    .bind(api)
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        to,
        [
            ("engineering".to_owned(), "uiux".to_owned()),
            ("engineering".to_owned(), "engineering".to_owned())
        ]
    );
}
