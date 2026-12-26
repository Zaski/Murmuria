//! The department board: asks one department makes of another and the deliveries a finished piece hands to the
//! pieces that wait for it. Posts are stored in [`store`]; the board is read per piece and per project.

pub mod store;
#[cfg(test)]
mod tests;

pub use store::{
    BoardPostView, BoardStore, CancelledAsks, NewPost, PieceRef, cancel_asked, deliver_when_done,
    insert_post, post_deliveries,
};

#[cfg(test)]
pub(crate) mod testing {
    use sqlx::SqlitePool;

    use super::{NewPost, insert_post};

    /// Write a post from a department (and maybe a piece) to another, in the request of the piece it comes from,
    /// or of the piece it is for when it comes from none, as the board writes it. Returns its id.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn post(
        pool: &SqlitePool,
        project: i64,
        kind: &str,
        from: (&str, Option<i64>),
        to: (&str, Option<i64>),
        reply_to: Option<i64>,
        title: &str,
        body: &str,
        done_when: &str,
    ) -> i64 {
        let request_id: Option<i64> =
            sqlx::query_scalar("SELECT request_id FROM tasks WHERE id = coalesce(?, ?)")
                .bind(from.1)
                .bind(to.1)
                .fetch_optional(pool)
                .await
                .unwrap()
                .flatten();
        let mut conn = pool.acquire().await.unwrap();
        insert_post(
            &mut conn,
            &NewPost {
                project_id: project,
                request_id,
                kind,
                from_department: from.0,
                to_department: to.0,
                from_piece: from.1,
                for_piece: to.1,
                reply_to,
                title,
                body,
                done_when,
                created_at: 1,
            },
        )
        .await
        .unwrap()
    }
}
