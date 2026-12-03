//! A host exit request needs a saved, frozen Notes session before irreversible work.
use std::sync::Mutex;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitKind {
    Update { interactive: bool },
    Control,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitStatus {
    Requested,
    Granted,
    Denied,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitRequest {
    pub id: u64,
    pub kind: ExitKind,
    pub status: ExitStatus,
}
#[derive(Default)]
struct State {
    next: u64,
    current: Option<ExitRequest>,
}
#[derive(Default)]
pub struct ExitPermit(Mutex<State>);
impl ExitPermit {
    pub fn request(&self, kind: ExitKind) -> ExitRequest {
        let mut s = self.0.lock().unwrap();
        if let Some(r) = s.current.filter(|r| r.kind == kind) {
            return r;
        }
        s.next += 1;
        let r = ExitRequest {
            id: s.next,
            kind,
            status: ExitStatus::Requested,
        };
        s.current = Some(r);
        r
    }
    pub fn current(&self) -> Option<ExitRequest> {
        self.0.lock().unwrap().current
    }
    pub fn grant(&self, id: u64) -> bool {
        self.complete(id, ExitStatus::Granted)
    }
    pub fn reject(&self, id: u64) -> bool {
        self.complete(id, ExitStatus::Denied)
    }
    fn complete(&self, id: u64, status: ExitStatus) -> bool {
        let mut s = self.0.lock().unwrap();
        let Some(r) = s
            .current
            .as_mut()
            .filter(|r| r.id == id && r.status == ExitStatus::Requested)
        else {
            return false;
        };
        r.status = status;
        true
    }
    pub fn consume_control(&self, request: ExitRequest) -> bool {
        if request.kind != ExitKind::Control || request.status != ExitStatus::Granted {
            return false;
        }
        let mut s = self.0.lock().unwrap();
        if s.current != Some(request) {
            return false;
        }
        s.current = None;
        true
    }
    pub fn cancel(&self, id: u64) {
        let mut s = self.0.lock().unwrap();
        if s.current.is_some_and(|r| r.id == id) {
            s.current = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_completion_consumes_only_the_same_current_granted_request_once() {
        let gate = ExitPermit::default();
        let request = gate.request(ExitKind::Control);
        assert!(!gate.consume_control(request));
        assert!(gate.reject(request.id));
        assert!(!gate.consume_control(gate.current().unwrap()));
        gate.cancel(request.id);
        let retry = gate.request(ExitKind::Control);
        assert!(gate.grant(retry.id));
        let granted = gate.current().unwrap();
        assert!(!gate.consume_control(ExitRequest {
            id: request.id,
            ..granted
        }));
        assert!(gate.consume_control(granted));
        assert!(gate.current().is_none());
        assert!(!gate.consume_control(granted));
        let update = gate.request(ExitKind::Update { interactive: true });
        assert!(gate.grant(update.id));
        assert!(!gate.consume_control(gate.current().unwrap()));
        assert!(gate.current().is_some());
    }
    #[test]
    fn stale_save_permission_cannot_authorize_a_new_exit() {
        let gate = ExitPermit::default();
        let old = gate.request(ExitKind::Update { interactive: false });
        gate.cancel(old.id);
        let new = gate.request(ExitKind::Update { interactive: true });
        assert!(!gate.grant(old.id));
        assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
        assert!(gate.reject(new.id));
        assert!(!gate.grant(new.id));
        gate.cancel(new.id);
        let retry = gate.request(ExitKind::Control);
        assert!(gate.grant(retry.id));
        assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    }
}
