use super::{Projects, Snapshot};
use std::sync::{MutexGuard, PoisonError};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;

pub(super) const BACKLOG: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectIdentity {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentProjectChange {
    pub previous: Option<ProjectIdentity>,
    pub current: Option<ProjectIdentity>,
}

pub struct ProjectChanges {
    initial: Option<CurrentProjectChange>,
    later: broadcast::Receiver<CurrentProjectChange>,
}

impl ProjectChanges {
    pub async fn recv(&mut self) -> Result<CurrentProjectChange, RecvError> {
        match self.initial.take() {
            Some(change) => Ok(change),
            None => self.later.recv().await,
        }
    }
}

impl Snapshot {
    pub(super) fn current(&self) -> Option<ProjectIdentity> {
        let id = self.active_id.as_deref()?;
        let project = self.projects.iter().find(|p| p.id == id)?;
        Some(ProjectIdentity {
            id: project.id.clone(),
            name: project.name.clone(),
        })
    }
}

impl Projects {
    pub fn current(&self) -> Option<ProjectIdentity> {
        self.announced().clone()
    }

    pub fn subscribe(&self) -> ProjectChanges {
        let announced = self.announced();
        ProjectChanges {
            initial: announced.clone().map(|project| CurrentProjectChange {
                previous: None,
                current: Some(project),
            }),
            later: self.0.changes.subscribe(),
        }
    }

    pub(crate) fn revisions(&self) -> watch::Receiver<u64> {
        self.0.revisions.subscribe()
    }

    pub(super) fn commit(&self, state: &mut Snapshot) -> Snapshot {
        state.revision += 1;
        self.0.revisions.send_replace(state.revision);
        let current = state.current();
        let mut announced = self.announced();
        if *announced != current {
            let previous = std::mem::replace(&mut *announced, current.clone());
            let _ = self
                .0
                .changes
                .send(CurrentProjectChange { previous, current });
        }
        state.clone()
    }

    fn announced(&self) -> MutexGuard<'_, Option<ProjectIdentity>> {
        self.0
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
