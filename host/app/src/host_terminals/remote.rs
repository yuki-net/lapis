use std::path::{Path, PathBuf};

use protocol_wire::{
    ResponseBody, SessionId, TerminalEvent, TerminalRequest, TerminalResponse, TerminalSnapshot,
    WorkspaceId, WorkspaceRelativePath,
};

use crate::BackendHost;

/// リモート接続の Terminal 要求を Host の service で実行する。
pub(crate) fn dispatch(
    host: &BackendHost,
    session: &SessionId,
    workspace: &WorkspaceId,
    request: TerminalRequest,
) -> ResponseBody {
    if request.workspace_id() != workspace {
        return error(protocol_wire::WORKSPACE_MISMATCH);
    }
    let Some(root) = host.workspace_root(workspace) else {
        return error(protocol_wire::NOT_FOUND);
    };
    let Some(cwd) = resolve(&root, request.cwd()) else {
        return error(protocol_wire::INVALID_PATH);
    };
    let service = host.terminals_service();
    let caller = session.as_str();
    let name = workspace.as_str();
    let result = match request {
        TerminalRequest::Start { columns, rows, .. } => service
            .start(name, caller, &cwd, columns, rows, None)
            .map(|id| TerminalResponse::Started { id }),
        TerminalRequest::StartProfile {
            columns,
            rows,
            profile,
            ..
        } => service
            .start(name, caller, &cwd, columns, rows, profile.as_ref())
            .map(|id| TerminalResponse::Started { id }),
        TerminalRequest::Profiles { .. } => service
            .profiles_for(name, &cwd)
            .map(|profiles| TerminalResponse::Profiles { profiles }),
        TerminalRequest::List { .. } => service
            .list(name, &cwd)
            .map(|sessions| TerminalResponse::Sessions { sessions }),
        TerminalRequest::Attach { id, .. } => service
            .attach(name, caller, &id)
            .map(|snapshot| TerminalResponse::Attached { snapshot }),
        TerminalRequest::Input { id, input, .. } => service
            .input(name, caller, &id, &input)
            .map(|()| completed()),
        TerminalRequest::Resize {
            id, columns, rows, ..
        } => service
            .resize(name, caller, &id, columns, rows)
            .map(|()| completed()),
        TerminalRequest::Poll { id, .. } => service
            .poll(name, caller, &id)
            .map(|events| TerminalResponse::Events { events }),
        TerminalRequest::Terminate { id, .. } => {
            service.terminate(name, caller, &id).map(|()| completed())
        }
        TerminalRequest::Claim { id, .. } => service.claim(name, caller, &id).map(|()| completed()),
        TerminalRequest::Release { id, .. } => {
            service.release(name, caller, &id).map(|()| completed())
        }
    };
    match result {
        Ok(response) => ResponseBody::Terminal(relative(response, &root)),
        Err(message) => ResponseBody::Error(
            protocol_wire::ProtocolError::new(
                protocol_wire::ErrorCode::try_new(protocol_wire::INTERNAL).expect("built-in error"),
            )
            .with_detail(message.to_string()),
        ),
    }
}

fn completed() -> TerminalResponse {
    TerminalResponse::Completed
}

fn resolve(root: &Path, relative: Option<&WorkspaceRelativePath>) -> Option<PathBuf> {
    let path = match relative {
        Some(relative) => root.join(relative.as_str()),
        None => root.to_owned(),
    };
    let resolved = path.canonicalize().ok()?;
    resolved.starts_with(root).then_some(resolved)
}

/// 応答の snapshot から Host の絶対 path を除き、Workspace 相対 path にする。
fn relative(response: TerminalResponse, root: &Path) -> TerminalResponse {
    let relative_snapshot = |mut snapshot: TerminalSnapshot| {
        snapshot.cwd = snapshot
            .cwd
            .strip_prefix(root)
            .map(Path::to_owned)
            .unwrap_or_default();
        snapshot
    };
    match response {
        TerminalResponse::Started { id } => TerminalResponse::Started { id },
        TerminalResponse::Profiles { profiles } => TerminalResponse::Profiles { profiles },
        TerminalResponse::Sessions { sessions } => TerminalResponse::Sessions {
            sessions: sessions.into_iter().map(relative_snapshot).collect(),
        },
        TerminalResponse::Attached { snapshot } => TerminalResponse::Attached {
            snapshot: relative_snapshot(snapshot),
        },
        TerminalResponse::Events { events } => TerminalResponse::Events {
            events: events
                .into_iter()
                .map(|event| match event {
                    TerminalEvent::Snapshot(snapshot) => {
                        TerminalEvent::Snapshot(relative_snapshot(snapshot))
                    }
                    other => other,
                })
                .collect(),
        },
        TerminalResponse::Completed => TerminalResponse::Completed,
    }
}

fn error(code: &str) -> ResponseBody {
    ResponseBody::Error(protocol_wire::ProtocolError::new(
        protocol_wire::ErrorCode::try_new(code).expect("built-in error"),
    ))
}
