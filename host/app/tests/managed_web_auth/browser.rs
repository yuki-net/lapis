use std::{
    process::{Child, Command, Stdio},
    time::Duration,
};

use protocol_wire::*;
use sha2::Digest;

use super::support::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "SNOWFAIRY_TEST_WEB_EXECUTABLE、SNOWFAIRY_TEST_WEB_DIST、SNOWFAIRY_TEST_CHROME を指定して実行する"]
async fn browser_invitation_connects_and_reloads_on_tailscale_http() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let chrome =
        std::path::PathBuf::from(std::env::var_os("SNOWFAIRY_TEST_CHROME").expect("chrome"));
    let bind = std::env::var("SNOWFAIRY_TEST_WEB_ADDRESS").unwrap_or_else(|_| "127.0.0.1".into());
    let loopback = bind.parse::<std::net::Ipv4Addr>().unwrap().is_loopback();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("README.md"), "# Web test\n").unwrap();
    let state = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let host = ManagedHost::start(root.path(), state.path());
    // ページサーバーは Host とは別プロセスで起動する。
    let page = WebPage::start(&bind);
    let page_url = page.page_url.clone();
    let mut owner = host.owner().await;
    let web_address = host.web_address();
    let ResponseBody::HostInvite(invite) = request(
        &mut owner,
        "invite",
        RequestBody::HostInvite(HostInviteRequest {}),
    )
    .await
    else {
        panic!("invitation failed")
    };
    let page_host = page_url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .rsplit_once(':')
        .unwrap()
        .0;
    let sha256 = format!("{:x}", sha2::Sha256::digest(host.certificate()));
    let invite_fragment = |token: &str| {
        protocol_wire::InviteFragment::new(
            format!("{page_host}:{}", web_address.port()),
            token,
            &sha256,
        )
        .unwrap()
    };
    let url = zeroize::Zeroizing::new(format!(
        "{page_url}{}",
        invite_fragment(&invite.token).fragment()
    ));

    let mut command = Command::new(chrome);
    command
        .args([
            "--headless=new",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu",
            "--use-angle=swiftshader",
            "--enable-unsafe-swiftshader",
            "--no-proxy-server",
            "--remote-debugging-port=0",
        ])
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    struct Browser(Child);
    impl Drop for Browser {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _browser = Browser(command.spawn().unwrap());
    let port_file = profile.path().join("DevToolsActivePort");
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let endpoint = loop {
        if let Ok(content) = std::fs::read_to_string(&port_file) {
            let mut lines = content.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                break format!("ws://127.0.0.1:{port}{path}");
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "browser did not start"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let (mut socket, _) = tokio_tungstenite::connect_async(endpoint).await.unwrap();
    async fn call(
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        id: u32,
        session: Option<&str>,
        method: &str,
        params: serde_json::Value,
    ) -> serde_json::Value {
        let mut message = serde_json::json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        socket
            .send(Message::Text(message.to_string().into()))
            .await
            .unwrap();
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(10), socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let Ok(value) =
                serde_json::from_str::<serde_json::Value>(reply.to_text().unwrap_or(""))
            else {
                continue;
            };
            if value["id"].as_u64() == Some(u64::from(id)) {
                assert!(value.get("error").is_none(), "browser command failed");
                return value["result"].clone();
            }
        }
    }
    let target = call(
        &mut socket,
        1,
        None,
        "Target.createTarget",
        serde_json::json!({"url":"about:blank"}),
    )
    .await;
    let attached = call(
        &mut socket,
        2,
        None,
        "Target.attachToTarget",
        serde_json::json!({"targetId":target["targetId"],"flatten":true}),
    )
    .await;
    let session = attached["sessionId"].as_str().unwrap().to_owned();
    call(
        &mut socket,
        3,
        Some(&session),
        "Page.enable",
        serde_json::json!({}),
    )
    .await;
    call(
        &mut socket,
        4,
        Some(&session),
        "Runtime.enable",
        serde_json::json!({}),
    )
    .await;
    call(
        &mut socket,
        5,
        Some(&session),
        "Page.navigate",
        serde_json::json!({"url":url.as_str()}),
    )
    .await;
    let mut next_id = 10;
    let mut first_origin = None;
    for reload in [false, true] {
        if reload {
            call(
                &mut socket,
                next_id,
                Some(&session),
                "Page.reload",
                serde_json::json!({}),
            )
            .await;
            next_id += 1;
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        loop {
            let state = call(&mut socket, next_id, Some(&session), "Runtime.evaluate", serde_json::json!({"expression":"JSON.stringify({state:document.body?.dataset.snowfairy,path:location.pathname,hash:location.hash,origin:performance.timeOrigin,secure:window.isSecureContext})","returnByValue":true})).await;
            next_id += 1;
            let data = state["result"]["value"]
                .as_str()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
            if let Some(data) = data {
                assert_ne!(data["state"], "error", "Web client initialization failed");
                if data["state"] == "ready"
                    && data["path"] != "/"
                    && (!reload || data["origin"].as_f64() != first_origin)
                {
                    assert!(!data["hash"].as_str().unwrap_or("").contains("token"));
                    assert_eq!(data["secure"], loopback);
                    if !reload {
                        first_origin = data["origin"].as_f64();
                    }
                    break;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Web client did not become ready"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let ResponseBody::HostDeviceList(list) = request(
        &mut owner,
        "web-devices",
        RequestBody::HostDeviceList(HostDeviceListRequest {}),
    )
    .await
    else {
        panic!("devices")
    };
    let device = list
        .devices
        .iter()
        .find(|device| device.kind == "web" && device.status == "approved")
        .expect("browser device");
    assert!(matches!(
        request(
            &mut owner,
            "web-revoke",
            RequestBody::HostDeviceRevoke(HostDeviceRevokeRequest {
                device_id: device.id.clone()
            })
        )
        .await,
        ResponseBody::HostDeviceRevoke(HostDeviceRevokeResponse { revoked: true })
    ));
    call(
        &mut socket,
        next_id,
        Some(&session),
        "Page.reload",
        serde_json::json!({}),
    )
    .await;
    next_id += 1;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let state = call(&mut socket, next_id, Some(&session), "Runtime.evaluate", serde_json::json!({"expression":"Boolean(document.querySelector('#login-error:not([hidden])'))","returnByValue":true})).await;
        next_id += 1;
        if state["result"]["value"] == true {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "revoked browser was not rejected"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let ResponseBody::HostInvite(invite) = request(
        &mut owner,
        "web-reinvite",
        RequestBody::HostInvite(HostInviteRequest {}),
    )
    .await
    else {
        panic!("reinvite")
    };
    let replacement = zeroize::Zeroizing::new(format!(
        "{page_url}{}",
        invite_fragment(&invite.token).fragment()
    ));
    call(
        &mut socket,
        next_id,
        Some(&session),
        "Page.navigate",
        serde_json::json!({"url":replacement.as_str()}),
    )
    .await;
    next_id += 1;
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    loop {
        let state = call(&mut socket, next_id, Some(&session), "Runtime.evaluate", serde_json::json!({"expression":"document.body?.dataset.snowfairy === 'ready' && location.pathname !== '/'","returnByValue":true})).await;
        next_id += 1;
        if state["result"]["value"] == true {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "reinvited browser did not reconnect"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let _ = socket
        .send(Message::Text(
            serde_json::json!({"id":next_id,"method":"Browser.close"})
                .to_string()
                .into(),
        ))
        .await;
}
