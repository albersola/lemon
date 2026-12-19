use std::{path::Path, sync::mpsc, time::Duration};

use anyhow::{Context, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::oneshot;
use uuid::Uuid;

const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_init", include_str!("../migrations/0001_init.sql")),
    ("0002_screens", include_str!("../migrations/0002_screens.sql")),
    ("0003_archived", include_str!("../migrations/0003_archived.sql")),
    ("0004_chat", include_str!("../migrations/0004_chat.sql")),
    ("0005_settings", include_str!("../migrations/0005_settings.sql")),
    ("0006_last_activity", include_str!("../migrations/0006_last_activity.sql")),
];

const RECENT_PROJECTS_KEPT: i64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Live,
    Exited,
    Lost,
}

impl SessionState {
    fn as_str(self) -> &'static str {
        match self {
            SessionState::Live => "live",
            SessionState::Exited => "exited",
            SessionState::Lost => "lost",
        }
    }

    fn parse(s: &str) -> Option<SessionState> {
        match s {
            "live" => Some(SessionState::Live),
            "exited" => Some(SessionState::Exited),
            "lost" => Some(SessionState::Lost),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatEventRow {
    pub seq: i64,
    pub ts: u64,
    pub event_json: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub id: Uuid,
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub project: Option<String>,
    pub repo: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub base_ref: Option<String>,
    pub started_at: u64,
    pub last_activity_at: u64,
    pub ended_at: Option<u64>,
    pub exit_code: Option<i64>,
    pub state: SessionState,
    pub archived_at: Option<u64>,
    pub external_session_id: Option<String>,
    pub chat_model: Option<String>,
    pub chat_effort: Option<String>,
    pub chat_mode: Option<String>,
}

enum Write {
    InsertSession(Box<SessionRow>),
    SetName { id: Uuid, name: String },
    SetBranch { id: Uuid, branch: Option<String> },
    SetArchived { id: Uuid, archived_at: Option<u64> },
    SetExternalSessionId { id: Uuid, external_session_id: Option<String> },
    SetChatConfig { id: Uuid, model: Option<String>, effort: Option<String>, mode: Option<String> },
    SetLastActivity { id: Uuid, at: u64 },
    MarkLive(Uuid),
    MarkExited { id: Uuid, code: i64, ended_at: u64 },
    DeleteSession(Uuid),
    TouchProject { path: String, at: u64 },
}

enum Cmd {
    Write(Write),
    Call(Box<dyn FnOnce(&mut Connection) + Send>),
}

#[derive(Clone)]
pub struct Db {
    tx: mpsc::Sender<Cmd>,
}

fn gone() -> anyhow::Error {
    anyhow!("database thread is gone")
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Db> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let mut conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        migrate(&mut conn).with_context(|| format!("migrating {}", path.display()))?;

        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("lemon-db".into()).spawn(move || run(conn, rx))?;
        Ok(Db { tx })
    }

    fn write(&self, w: Write) {
        if self.tx.send(Cmd::Write(w)).is_err() {
            tracing::error!("database thread is gone, change not saved");
        }
    }

    async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        let (tx, rx) = oneshot::channel();
        let job = Box::new(move |c: &mut Connection| {
            let _ = tx.send(f(c));
        });
        self.tx.send(Cmd::Call(job)).map_err(|_| gone())?;
        rx.await.map_err(|_| gone())?
    }

    pub fn insert_session(&self, row: SessionRow) {
        self.write(Write::InsertSession(Box::new(row)));
    }

    pub fn set_name(&self, id: Uuid, name: String) {
        self.write(Write::SetName { id, name });
    }

    pub fn set_branch(&self, id: Uuid, branch: Option<String>) {
        self.write(Write::SetBranch { id, branch });
    }

    pub fn set_archived(&self, id: Uuid, archived_at: Option<u64>) {
        self.write(Write::SetArchived { id, archived_at });
    }

    pub fn set_external_session_id(&self, id: Uuid, external_session_id: Option<String>) {
        self.write(Write::SetExternalSessionId { id, external_session_id });
    }

    pub fn set_chat_config(&self, id: Uuid, model: Option<String>, effort: Option<String>, mode: Option<String>) {
        self.write(Write::SetChatConfig { id, model, effort, mode });
    }

    pub fn set_last_activity(&self, id: Uuid, at: u64) {
        self.write(Write::SetLastActivity { id, at });
    }

    pub fn mark_live(&self, id: Uuid) {
        self.write(Write::MarkLive(id));
    }

    pub fn mark_exited(&self, id: Uuid, code: i64, ended_at: u64) {
        self.write(Write::MarkExited { id, code, ended_at });
    }

    pub fn delete_session(&self, id: Uuid) {
        self.write(Write::DeleteSession(id));
    }

    pub fn touch_project(&self, path: String, at: u64) {
        self.write(Write::TouchProject { path, at });
    }

    pub async fn append_chat_event(&self, id: Uuid, ts: u64, event_json: String) -> anyhow::Result<i64> {
        self.call(move |c| {
            c.prepare_cached(
                "INSERT INTO chat_events (session_id, ts, event_json)
                 SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM sessions WHERE id = ?1)",
            )?
            .execute(params![id.to_string(), ms(ts), event_json])?;
            Ok(c.last_insert_rowid())
        })
        .await
    }

    pub async fn load_chat_events(&self, id: Uuid) -> anyhow::Result<Vec<ChatEventRow>> {
        self.call(move |c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, ts, event_json FROM chat_events WHERE session_id = ?1 ORDER BY id ASC",
            )?;
            let mut rows = stmt.query([id.to_string()])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                out.push(ChatEventRow {
                    seq: r.get(0)?,
                    ts: r.get::<_, i64>(1)?.max(0) as u64,
                    event_json: r.get(2)?,
                });
            }
            Ok(out)
        })
        .await
    }

    pub async fn load_sessions(&self) -> anyhow::Result<Vec<SessionRow>> {
        self.call(|c| load_sessions(c)).await
    }

    pub async fn recent_projects(&self) -> anyhow::Result<Vec<String>> {
        self.call(|c| {
            let mut stmt = c.prepare_cached("SELECT path FROM projects_recent ORDER BY last_used DESC")?;
            let paths = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok(paths)
        })
        .await
    }

    pub async fn get_setting(&self, key: String) -> anyhow::Result<Option<(String, u64)>> {
        self.call(move |c| {
            let row: Option<(String, i64)> = c
                .prepare_cached("SELECT value_json, updated_at FROM app_settings WHERE key = ?1")?
                .query_row([key], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            Ok(row.map(|(v, ts)| (v, ts.max(0) as u64)))
        })
        .await
    }

    pub async fn save_setting(&self, key: String, value_json: String, updated_at: u64) -> anyhow::Result<()> {
        self.call(move |c| {
            c.prepare_cached(
                "INSERT INTO app_settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            )?
            .execute(params![key, value_json, ms(updated_at)])?;
            Ok(())
        })
        .await
    }

    pub async fn flush(&self) -> anyhow::Result<()> {
        self.call(|_| Ok(())).await
    }
}

fn migrate(conn: &mut Connection) -> anyhow::Result<()> {
    let applied = conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?.max(0) as usize;
    if applied > MIGRATIONS.len() {
        bail!(
            "database schema is version {applied}, newer than this lemon supports ({})",
            MIGRATIONS.len()
        );
    }
    for (i, (name, sql)) in MIGRATIONS.iter().enumerate().skip(applied) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql).with_context(|| format!("migration {name}"))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
        tracing::info!(migration = name, "applied database migration");
    }
    Ok(())
}

fn run(mut conn: Connection, rx: mpsc::Receiver<Cmd>) {
    for cmd in rx {
        match cmd {
            Cmd::Write(w) => {
                if let Err(e) = apply(&conn, w) {
                    tracing::error!("database write failed: {e:#}");
                }
            }
            Cmd::Call(f) => f(&mut conn),
        }
    }
}

fn ms(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn apply(c: &Connection, w: Write) -> anyhow::Result<()> {
    match w {
        Write::InsertSession(r) => {
            c.prepare_cached(
                "INSERT INTO sessions (id, name, command, cwd, project, repo, worktree, branch, base_ref,
                                       started_at, ended_at, exit_code, state, holder_version, archived_at,
                                       kind, external_session_id, chat_model, chat_effort, chat_mode,
                                       last_activity_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'chat', ?16, ?17, ?18, ?19,
                         ?20)",
            )?
            .execute(params![
                r.id.to_string(),
                r.name,
                r.command,
                r.cwd,
                r.project,
                r.repo,
                r.worktree,
                r.branch,
                r.base_ref,
                ms(r.started_at),
                r.ended_at.map(ms),
                r.exit_code,
                r.state.as_str(),
                env!("CARGO_PKG_VERSION"),
                r.archived_at.map(ms),
                r.external_session_id,
                r.chat_model,
                r.chat_effort,
                r.chat_mode,
                ms(r.last_activity_at),
            ])?;
        }
        Write::SetName { id, name } => {
            c.prepare_cached("UPDATE sessions SET name = ?2 WHERE id = ?1")?
                .execute(params![id.to_string(), name])?;
        }
        Write::SetBranch { id, branch } => {
            c.prepare_cached("UPDATE sessions SET branch = ?2 WHERE id = ?1")?
                .execute(params![id.to_string(), branch])?;
        }
        Write::SetArchived { id, archived_at } => {
            c.prepare_cached("UPDATE sessions SET archived_at = ?2 WHERE id = ?1")?
                .execute(params![id.to_string(), archived_at.map(ms)])?;
        }
        Write::SetExternalSessionId { id, external_session_id } => {
            c.prepare_cached("UPDATE sessions SET external_session_id = ?2 WHERE id = ?1")?
                .execute(params![id.to_string(), external_session_id])?;
        }
        Write::SetChatConfig { id, model, effort, mode } => {
            c.prepare_cached("UPDATE sessions SET chat_model = ?2, chat_effort = ?3, chat_mode = ?4 WHERE id = ?1")?
                .execute(params![id.to_string(), model, effort, mode])?;
        }
        Write::SetLastActivity { id, at } => {
            c.prepare_cached("UPDATE sessions SET last_activity_at = MAX(last_activity_at, ?2) WHERE id = ?1")?
                .execute(params![id.to_string(), ms(at)])?;
        }
        Write::MarkLive(id) => {
            c.prepare_cached("UPDATE sessions SET state = 'live', exit_code = NULL, ended_at = NULL WHERE id = ?1")?
                .execute([id.to_string()])?;
        }
        Write::MarkExited { id, code, ended_at } => {
            c.prepare_cached("UPDATE sessions SET state = 'exited', exit_code = ?2, ended_at = ?3 WHERE id = ?1")?
                .execute(params![id.to_string(), code, ms(ended_at)])?;
        }
        Write::DeleteSession(id) => {
            c.prepare_cached("DELETE FROM sessions WHERE id = ?1")?
                .execute([id.to_string()])?;
        }
        Write::TouchProject { path, at } => {
            c.prepare_cached(
                "INSERT INTO projects_recent (path, last_used) VALUES (?1, ?2)
                 ON CONFLICT (path) DO UPDATE SET last_used = excluded.last_used",
            )?
            .execute(params![path, ms(at)])?;
            c.prepare_cached(
                "DELETE FROM projects_recent WHERE path NOT IN
                   (SELECT path FROM projects_recent ORDER BY last_used DESC LIMIT ?1)",
            )?
            .execute([RECENT_PROJECTS_KEPT])?;
        }
    }
    Ok(())
}

fn load_sessions(c: &Connection) -> anyhow::Result<Vec<SessionRow>> {
    let mut stmt = c.prepare_cached(
        "SELECT id, name, command, cwd, project, repo, worktree, branch, base_ref,
                started_at, ended_at, exit_code, state, archived_at,
                external_session_id, chat_model, chat_effort, chat_mode, last_activity_at
         FROM sessions ORDER BY started_at",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let state: String = r.get(12)?;
        let (Ok(uuid), Some(state)) = (Uuid::parse_str(&id), SessionState::parse(&state)) else {
            tracing::warn!(id, state, "skipping malformed session row");
            continue;
        };
        out.push(SessionRow {
            id: uuid,
            name: r.get(1)?,
            command: r.get(2)?,
            cwd: r.get(3)?,
            project: r.get(4)?,
            repo: r.get(5)?,
            worktree: r.get(6)?,
            branch: r.get(7)?,
            base_ref: r.get(8)?,
            started_at: r.get::<_, i64>(9)?.max(0) as u64,
            last_activity_at: r.get::<_, i64>(18)?.max(0) as u64,
            ended_at: r.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u64),
            exit_code: r.get(11)?,
            state,
            archived_at: r.get::<_, Option<i64>>(13)?.map(|v| v.max(0) as u64),
            external_session_id: r.get(14)?,
            chat_model: r.get(15)?,
            chat_effort: r.get(16)?,
            chat_mode: r.get(17)?,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            let p = std::env::temp_dir().join(format!("lemon-db-test-{}", Uuid::new_v4()));
            TempDir(p)
        }
        fn db(&self) -> std::path::PathBuf {
            self.0.join("nested").join("lemon.db")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn row(name: &str, started_at: u64) -> SessionRow {
        SessionRow {
            id: Uuid::new_v4(),
            name: name.into(),
            command: "claude".into(),
            cwd: "/tmp/x".into(),
            project: Some("x".into()),
            repo: Some("/tmp/x".into()),
            worktree: None,
            branch: Some("main".into()),
            base_ref: None,
            started_at,
            last_activity_at: started_at,
            ended_at: None,
            exit_code: None,
            state: SessionState::Live,
            archived_at: None,
            external_session_id: None,
            chat_model: None,
            chat_effort: None,
            chat_mode: None,
        }
    }

    #[tokio::test]
    async fn session_lifecycle_roundtrip() {
        let dir = TempDir::new();
        let db = Db::open(&dir.db()).unwrap();
        let a = row("a", 1);
        let b = row("b", 2);
        db.insert_session(b.clone());
        db.insert_session(a.clone());
        db.set_name(a.id, "renamed".into());
        db.set_branch(a.id, Some("feature".into()));
        db.set_archived(a.id, Some(42));
        db.mark_exited(b.id, 0, 10);

        let rows = db.load_sessions().await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, a.id, "ordered by started_at");
        assert_eq!(rows[0].name, "renamed");
        assert_eq!(rows[0].branch.as_deref(), Some("feature"));
        assert_eq!(rows[0].archived_at, Some(42));
        assert_eq!(rows[0].state, SessionState::Live);
        assert_eq!(rows[1].state, SessionState::Exited);
        assert_eq!(rows[1].archived_at, None);
        assert_eq!((rows[1].exit_code, rows[1].ended_at), (Some(0), Some(10)));

        db.mark_live(b.id);
        let rows = db.load_sessions().await.unwrap();
        assert_eq!(rows[1].state, SessionState::Live);
        assert_eq!((rows[1].exit_code, rows[1].ended_at), (None, None));

        db.set_archived(a.id, None);
        let rows = db.load_sessions().await.unwrap();
        assert_eq!(rows[0].archived_at, None);

        db.set_last_activity(a.id, 50);
        db.set_last_activity(a.id, 30);
        let rows = db.load_sessions().await.unwrap();
        assert_eq!(rows[0].last_activity_at, 50, "last activity never goes backwards");
        assert_eq!(rows[1].last_activity_at, 2, "defaults to started_at");

        db.delete_session(a.id);
        let rows = db.load_sessions().await.unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![b.id]);
    }

    #[tokio::test]
    async fn chat_events_roundtrip_and_cascade_on_delete() {
        let dir = TempDir::new();
        let db = Db::open(&dir.db()).unwrap();
        let a = row("a", 1);
        db.insert_session(a.clone());
        db.flush().await.unwrap();
        let seq1 = db.append_chat_event(a.id, 100, r#"{"type":"error","message":"hi"}"#.into()).await.unwrap();
        let seq2 = db.append_chat_event(a.id, 200, r#"{"type":"error","message":"bye"}"#.into()).await.unwrap();
        assert!(seq2 > seq1);
        let events = db.load_chat_events(a.id).await.unwrap();
        assert_eq!(events.len(), 2);
        db.delete_session(a.id);
        let events = db.load_chat_events(a.id).await.unwrap();
        assert!(events.is_empty());
    }

    #[tokio::test]
    async fn recent_projects_most_recent_first() {
        let dir = TempDir::new();
        let db = Db::open(&dir.db()).unwrap();
        db.touch_project("/a".into(), 1);
        db.touch_project("/b".into(), 2);
        db.touch_project("/a".into(), 3);
        assert_eq!(db.recent_projects().await.unwrap(), vec!["/a", "/b"]);
    }

    #[tokio::test]
    async fn settings_round_trip_and_overwrite() {
        let dir = TempDir::new();
        let db = Db::open(&dir.db()).unwrap();
        assert_eq!(db.get_setting("ui".into()).await.unwrap(), None);
        db.save_setting("ui".into(), r#"{"defaultAgent":"agy"}"#.into(), 100)
            .await
            .unwrap();
        assert_eq!(
            db.get_setting("ui".into()).await.unwrap(),
            Some((r#"{"defaultAgent":"agy"}"#.into(), 100))
        );
        db.save_setting("ui".into(), r#"{"defaultAgent":"claude"}"#.into(), 200)
            .await
            .unwrap();
        assert_eq!(
            db.get_setting("ui".into()).await.unwrap(),
            Some((r#"{"defaultAgent":"claude"}"#.into(), 200))
        );
    }

    #[test]
    fn last_activity_migration_backfills_from_chat_events() {
        let dir = TempDir::new();
        std::fs::create_dir_all(dir.db().parent().unwrap()).unwrap();
        let mut conn = Connection::open(dir.db()).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        for (_, sql) in &MIGRATIONS[..5] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 5).unwrap();
        conn.execute_batch(
            "INSERT INTO sessions (id, name, command, cwd, started_at, state, holder_version)
             VALUES ('a', 'a', 'claude', '/tmp', 10, 'live', 'x'), ('b', 'b', 'claude', '/tmp', 20, 'live', 'x');
             INSERT INTO chat_events (session_id, ts, event_json) VALUES ('a', 100, '{}'), ('a', 300, '{}');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let get = |id: &str| -> i64 {
            conn.query_row("SELECT last_activity_at FROM sessions WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(get("a"), 300);
        assert_eq!(get("b"), 20);
    }

    #[test]
    fn newer_schema_is_rejected() {
        let dir = TempDir::new();
        drop(Db::open(&dir.db()).unwrap());
        let conn = Connection::open(dir.db()).unwrap();
        conn.pragma_update(None, "user_version", MIGRATIONS.len() as i64 + 1).unwrap();
        drop(conn);
        assert!(Db::open(&dir.db()).is_err());
    }
}
