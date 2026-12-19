use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::Duration,
};

use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    config::Config,
    db::{Db, SessionRow},
    session::{AppEvent, Session, SessionInfo, SpawnOpts},
    update::Updater,
    workspace::{
        providers::ProviderCache,
        usage::{QuotaCache, StatsCache},
    },
};

pub const KILL_GRACE: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    sessions: Arc<RwLock<HashMap<Uuid, Arc<Session>>>>,
    bus: broadcast::Sender<AppEvent>,
    pub db: Db,
    pub usage: Arc<QuotaCache>,
    pub stats: Arc<StatsCache>,
    pub providers: Arc<ProviderCache>,
    pub updater: Arc<Updater>,
    pub shutdown: CancellationToken,
}

impl AppState {
    pub fn new(config: Config, db: Db) -> AppState {
        AppState {
            updater: Arc::new(Updater::new(&config)),
            config: Arc::new(config),
            sessions: Default::default(),
            bus: broadcast::channel(1024).0,
            db,
            usage: QuotaCache::new(),
            stats: StatsCache::new(),
            providers: ProviderCache::new(),
            shutdown: CancellationToken::new(),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.bus.subscribe()
    }

    pub fn restore(&self, rows: Vec<SessionRow>) {
        let mut live = 0usize;
        let mut archived = 0usize;
        for row in rows {
            let s = Session::restore(row, self.bus.clone(), self.db.clone());
            if s.archived_at().is_some() {
                archived += 1;
            } else if s.running() {
                live += 1;
            }
            self.sessions.write().unwrap().insert(s.id, s);
        }
        tracing::info!(live, archived, "sessions restored");
    }

    pub fn get_session(&self, id: &Uuid) -> Option<Arc<Session>> {
        self.sessions.read().unwrap().get(id).cloned()
    }

    pub fn remove_session(&self, id: &Uuid) -> Option<Arc<Session>> {
        self.sessions.write().unwrap().remove(id)
    }

    pub fn all(&self) -> Vec<Arc<Session>> {
        self.sessions.read().unwrap().values().cloned().collect()
    }

    pub fn snapshot(&self) -> Vec<SessionInfo> {
        let mut v: Vec<SessionInfo> = self.all().iter().map(|s| s.info()).collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.last_activity_at));
        v
    }

    pub async fn ticker(self) {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            for s in self.all() {
                s.tick();
            }
        }
    }

    pub async fn shutdown_sessions(&self) {
        let mut set = tokio::task::JoinSet::new();
        for s in self.all() {
            set.spawn(async move {
                s.cancel_chat();
                s.terminate_shell(KILL_GRACE).await;
            });
        }
        set.join_all().await;
    }

    pub async fn start(&self, opts: SpawnOpts) -> anyhow::Result<SessionInfo> {
        let session = Session::launch(
            opts,
            self.bus.clone(),
            self.db.clone(),
            self.config.home.clone(),
            self.config.attachments.clone(),
        )
        .await?;
        let info = session.info();
        tracing::info!(
            id = %info.id,
            agent = info.agent.as_str(),
            name = %info.name,
            cwd = %info.cwd,
            "session created"
        );
        self.sessions.write().unwrap().insert(session.id, session);
        let _ = self.bus.send(AppEvent::Created { session: info.clone() });
        Ok(info)
    }
}
