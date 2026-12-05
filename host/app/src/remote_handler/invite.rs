//! 招待の発行と、招待に載せられる接続先の列挙。

use crate::InvitationMaterial;
use host_remote::SharedRemoteAuth;
use protocol_wire::*;
use std::sync::Arc;

/// 一回限りの招待を発行する。封筒（リンク）の組み立ては Client が行う。
pub(super) fn invite(
    auth: Option<SharedRemoteAuth>,
    invitation: Option<Arc<InvitationMaterial>>,
    workspace: &WorkspaceId,
) -> ResponseBody {
    let (Some(auth), Some(invitation)) = (auth, invitation) else {
        return super::error(UNSUPPORTED);
    };
    let Ok(mut auth) = auth.lock() else {
        return super::error(INTERNAL);
    };
    let Ok(token) = auth.begin_user_session_pairing(workspace.clone()) else {
        return super::error(INTERNAL);
    };
    let Some(expires_at) = auth.pairing_expires_at(&token) else {
        return super::error(INTERNAL);
    };
    ResponseBody::HostInvite(invitation.response(&token, workspace.as_str(), expires_at))
}

/// 案内できる接続先を推奨順で返す。
pub(super) fn addresses(invitation: Option<Arc<InvitationMaterial>>) -> ResponseBody {
    let Some(invitation) = invitation else {
        return super::error(UNSUPPORTED);
    };
    let Some(addresses) = invitation.addresses() else {
        return super::error(INTERNAL);
    };
    ResponseBody::HostAddressList(HostAddressListResponse {
        addresses: addresses.iter().map(ToString::to_string).collect(),
    })
}
