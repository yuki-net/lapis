use super::*;
use super::{native, process_info_bindings, pty_bindings};

#[cfg(feature = "worker")]
pub(crate) struct WorkerState {
    limits: StoreLimits,
    wasi: WasiCtx,
    table: ResourceTable,
    pub(crate) extension: String,
    pub(crate) broker: Option<Broker>,
}

#[cfg(feature = "worker")]
pub(crate) type Broker =
    Arc<dyn Fn(&str, &str, serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync>;

#[cfg(feature = "worker")]
impl WasiView for WorkerState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

#[cfg(feature = "worker")]
struct Loaded {
    store: Store<WorkerState>,
    instance: Instance,
}

#[cfg(feature = "worker")]
enum LoadedExtension {
    Component(Loaded),
    Native(native::NativeExtension),
}

/// Host が検証した拡張を同じプロセス内で管理する。
#[cfg(feature = "worker")]
pub struct ExtensionRuntime {
    engine: Engine,
    loaded: BTreeMap<String, LoadedExtension>,
    pub(crate) broker: Option<Broker>,
}

#[cfg(feature = "worker")]
impl ExtensionRuntime {
    pub fn new() -> Result<Self, String> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(|error| error.to_string())?;
        Ok(Self {
            engine,
            loaded: BTreeMap::new(),
            broker: None,
        })
    }

    pub fn activate(&mut self, id: &str, bytes: &[u8]) -> Result<(), String> {
        self.activate_with_contracts(id, bytes, false)
    }

    fn validate_new_id(&self, id: &str) -> Result<(), String> {
        if id.is_empty()
            || id.len() > 128
            || !id.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'-' | b'_')
            })
        {
            return Err("invalid extension id".into());
        }
        if self.loaded.contains_key(id) {
            return Err("extension is already active".into());
        }
        if self.loaded.len() >= MAX_EXTENSIONS {
            return Err("extension limit exceeded".into());
        }
        Ok(())
    }

    /// 検証済みの native 拡張を component と同じ目録で管理する。
    ///
    /// # Safety
    /// 呼び出し側は `NativeExtension::load_verified` の安全条件を満たすこと。
    pub unsafe fn activate_native_verified(
        &mut self,
        id: &str,
        path: &std::path::Path,
        broker: native::NativeBroker,
    ) -> Result<(), String> {
        self.validate_new_id(id)?;
        let extension = unsafe { native::NativeExtension::load_verified(path, broker) }?;
        self.loaded
            .insert(id.to_owned(), LoadedExtension::Native(extension));
        Ok(())
    }

    /// 検証済み snapshot を native 拡張として登録する（Windows）。
    ///
    /// # Safety
    /// bytes が信頼できる実行コードであることを呼び出し側が保証する。
    #[cfg(windows)]
    pub unsafe fn activate_native_verified_bytes(
        &mut self,
        id: &str,
        bytes: &[u8],
        broker: native::NativeBroker,
    ) -> Result<(), String> {
        self.validate_new_id(id)?;
        let extension = unsafe { native::NativeExtension::load_verified_bytes(bytes, broker) }?;
        self.loaded
            .insert(id.to_owned(), LoadedExtension::Native(extension));
        Ok(())
    }

    fn activate_with_contracts(
        &mut self,
        id: &str,
        bytes: &[u8],
        require_dispatch: bool,
    ) -> Result<(), String> {
        self.validate_new_id(id)?;
        if bytes.len() > MAX_COMPONENT_BYTES {
            return Err("extension limit exceeded".into());
        }
        let component = Component::new(&self.engine, bytes).map_err(|error| error.to_string())?;
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT)
            .memories(4)
            .instances(32)
            .tables(32)
            .table_elements(100_000)
            .build();
        // WASI の既定値は環境変数・ファイル・ネットワークを公開しない。
        let state = WorkerState {
            limits,
            wasi: WasiCtxBuilder::new().build(),
            table: ResourceTable::new(),
            extension: id.to_owned(),
            broker: self.broker.clone(),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(CALL_FUEL)
            .map_err(|error| error.to_string())?;
        let mut linker = Linker::<WorkerState>::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|error| error.to_string())?;
        pty_bindings::snowfairy::pty::sessions::add_to_linker::<
            WorkerState,
            wasmtime::component::HasSelf<WorkerState>,
        >(&mut linker, |state| state)
        .map_err(|error| error.to_string())?;
        process_info_bindings::snowfairy::process_info::host::add_to_linker::<
            WorkerState,
            wasmtime::component::HasSelf<WorkerState>,
        >(&mut linker, |state| state)
        .map_err(|error| error.to_string())?;
        let instance = linker
            .instantiate(&mut store, &component)
            .map_err(|error| error.to_string())?;
        // 実行前に停止用 export も含めて契約を確認する。
        instance
            .get_typed_func::<(), ()>(&mut store, "deactivate")
            .map_err(|error| error.to_string())?;
        if require_dispatch {
            instance
                .get_typed_func::<(&str, &str, &str, &str), (Result<String, String>,)>(
                    &mut store, "dispatch",
                )
                .map_err(|_| "extension does not implement dispatch v1".to_owned())?;
        }
        let activate = instance
            .get_typed_func::<(), ()>(&mut store, "activate")
            .map_err(|error| error.to_string())?;
        activate
            .call(&mut store, ())
            .map_err(|error| error.to_string())?;
        self.loaded.insert(
            id.to_owned(),
            LoadedExtension::Component(Loaded { store, instance }),
        );
        Ok(())
    }

    pub fn deactivate(&mut self, id: &str) -> Result<(), String> {
        let loaded = self
            .loaded
            .remove(id)
            .ok_or_else(|| "extension is not active".to_owned())?;
        let mut loaded = match loaded {
            LoadedExtension::Native(mut extension) => return extension.deactivate(),
            LoadedExtension::Component(component) => component,
        };
        loaded
            .store
            .set_fuel(CALL_FUEL)
            .map_err(|error| error.to_string())?;
        let func = loaded
            .instance
            .get_typed_func::<(), ()>(&mut loaded.store, "deactivate")
            .map_err(|error| error.to_string())?;
        func.call(&mut loaded.store, ())
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// 拡張操作を実行する。payload の検証と操作権限は呼び出し元の契約が担う。
    pub fn dispatch(
        &mut self,
        id: &str,
        operation: &str,
        payload: &str,
        context: &InvocationContext,
    ) -> Result<String, String> {
        if !context.valid()
            || operation.is_empty()
            || operation.len() > 256
            || payload.len() > MAX_DISPATCH_BYTES
        {
            return Err("invalid dispatch request".into());
        }
        let loaded = self.loaded.get_mut(id).ok_or("extension is not active")?;
        let loaded = match loaded {
            LoadedExtension::Native(extension) => {
                return extension.dispatch(operation, payload, context);
            }
            LoadedExtension::Component(component) => component,
        };
        loaded
            .store
            .set_fuel(CALL_FUEL)
            .map_err(|error| error.to_string())?;
        let function = loaded
            .instance
            .get_typed_func::<(&str, &str, &str, &str), (Result<String, String>,)>(
                &mut loaded.store,
                "dispatch",
            )
            .map_err(|_| "extension does not support dispatch v1".to_owned())?;
        let (result,) = function
            .call(
                &mut loaded.store,
                (operation, payload, &context.session, &context.workspace),
            )
            .map_err(|error| error.to_string())?;
        if result
            .as_ref()
            .map_or_else(|error| error.len(), |value| value.len())
            > MAX_DISPATCH_BYTES
        {
            return Err("dispatch response too large".into());
        }
        result
    }

    pub fn handle(&mut self, request: Request) -> Response {
        if matches!(request, Request::Handshake) {
            return Response {
                ok: true,
                error: None,
                lifecycle_version: Some(LIFECYCLE_VERSION.to_owned()),
                pty_version: Some(PTY_VERSION.to_owned()),
                process_info_version: Some(PROCESS_INFO_VERSION.to_owned()),
                dispatch_version: Some(DISPATCH_VERSION.to_owned()),
                native_version: if cfg!(windows) {
                    Some("1.0.0".to_owned())
                } else {
                    None
                },
                result: None,
            };
        }
        if let Request::Dispatch {
            id,
            operation,
            payload,
            context,
        } = request
        {
            return match self.dispatch(&id, &operation, &payload, &context) {
                Ok(result) => Response {
                    ok: true,
                    error: None,
                    lifecycle_version: None,
                    pty_version: None,
                    process_info_version: None,
                    dispatch_version: None,
                    native_version: None,
                    result: Some(result),
                },
                Err(error) => Response {
                    ok: false,
                    error: Some(error),
                    lifecycle_version: None,
                    pty_version: None,
                    process_info_version: None,
                    dispatch_version: None,
                    native_version: None,
                    result: None,
                },
            };
        }
        let result = match request {
            Request::Handshake | Request::Dispatch { .. } => unreachable!(),
            Request::Activate {
                id,
                component,
                require_dispatch,
            } => {
                if component.len() > MAX_COMPONENT_BYTES.div_ceil(3) * 4 {
                    Err("component limit exceeded".into())
                } else {
                    STANDARD
                        .decode(component)
                        .map_err(|_| "invalid component encoding".to_owned())
                        .and_then(|bytes| {
                            self.activate_with_contracts(&id, &bytes, require_dispatch)
                        })
                }
            }
            Request::ActivateNative { .. } => {
                Err("native image requires trusted worker input".into())
            }
            Request::Deactivate { id } => self.deactivate(&id),
            Request::Shutdown => {
                let ids: Vec<_> = self.loaded.keys().cloned().collect();
                let mut failure = None;
                for id in ids {
                    if let Err(error) = self.deactivate(&id) {
                        failure.get_or_insert(error);
                    }
                }
                failure.map_or(Ok(()), Err)
            }
        };
        match result {
            Ok(()) => Response {
                ok: true,
                error: None,
                lifecycle_version: None,
                pty_version: None,
                process_info_version: None,
                dispatch_version: None,
                native_version: None,
                result: None,
            },
            Err(error) => Response {
                ok: false,
                error: Some(error),
                lifecycle_version: None,
                pty_version: None,
                process_info_version: None,
                dispatch_version: None,
                native_version: None,
                result: None,
            },
        }
    }

    /// # Safety
    /// native image は Host が信頼性と互換性を検証済みであること。
    pub(crate) unsafe fn handle_trusted(&mut self, request: Request) -> Response {
        let Request::ActivateNative { id, image } = request else {
            return self.handle(request);
        };
        let result: Result<(), String> = if image.len() > MAX_COMPONENT_BYTES.div_ceil(3) * 4 {
            Err("native image limit exceeded".to_owned())
        } else {
            let bytes = STANDARD
                .decode(image)
                .map_err(|_| "invalid native image encoding".to_owned());
            #[cfg(windows)]
            {
                bytes.and_then(|bytes| {
                    if bytes.len() > MAX_COMPONENT_BYTES {
                        return Err("native image limit exceeded".into());
                    }
                    let broker = self.broker.clone().ok_or("Host capability unavailable")?;
                    let extension_id = id.clone();
                    let callback: native::NativeBroker =
                        Arc::new(move |method, payload, _| broker(&extension_id, method, payload));
                    unsafe { self.activate_native_verified_bytes(&id, &bytes, callback) }
                })
            }
            #[cfg(not(windows))]
            {
                let _ = (id, bytes);
                Err("native extensions are unsupported on this platform".into())
            }
        };
        Response {
            ok: result.is_ok(),
            error: result.err(),
            lifecycle_version: None,
            pty_version: None,
            process_info_version: None,
            dispatch_version: None,
            native_version: None,
            result: None,
        }
    }
}
