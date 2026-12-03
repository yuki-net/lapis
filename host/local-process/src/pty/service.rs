use std::{
    collections::BTreeSet,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, atomic::Ordering, mpsc},
    thread,
};

use portable_pty::PtySize as NativeSize;
use protocol_types::process::pty::{
    PtyAttachmentId, PtyError, PtyOutput, PtyOwnerId, PtyService, PtySessionId, PtySize, PtySpawn,
};

use super::{
    LocalPtyService, MAX_SESSIONS, MAX_TRANSFER, OUTPUT_CAPACITY, Output, Process, Reservation,
    Session, error, valid_size,
};

impl PtyService for LocalPtyService {
    fn spawn(&self, owner: &PtyOwnerId, command: PtySpawn) -> Result<PtySessionId, PtyError> {
        if owner.0.is_empty()
            || owner.0.len() > 256
            || command.program.is_empty()
            || command.cwd.is_empty()
            || !valid_size(command.size)
        {
            return Err(PtyError("invalid PTY command or size".into()));
        }
        self.count
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                (value < MAX_SESSIONS).then_some(value + 1)
            })
            .map_err(|_| PtyError("PTY session limit exceeded".into()))?;
        let mut reservation = Reservation {
            count: &self.count,
            committed: false,
        };
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(error)?;
        let id = PtySessionId(random.iter().map(|byte| format!("{byte:02x}")).collect());
        let pty = portable_pty::native_pty_system()
            .openpty(NativeSize {
                rows: command.size.rows,
                cols: command.size.columns,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(error)?;
        let mut writer = pty.master.take_writer().map_err(error)?;
        let mut reader = pty.master.try_clone_reader().map_err(error)?;
        let mut builder = portable_pty::CommandBuilder::new(&command.program);
        #[cfg(windows)]
        builder.set_owned_process_tree(true);
        for arg in &command.args {
            builder.arg(arg);
        }
        for (key, value) in &command.env {
            builder.env(key, value);
        }
        builder.cwd(&command.cwd);
        let child = pty.slave.spawn_command(builder).map_err(error)?;
        drop(pty.slave);
        let process = Process {
            master: Some(pty.master),
            child,
            exit: None,
        };
        let output = Arc::new((Mutex::new(Output::default()), Condvar::new()));
        let reader_output = Arc::clone(&output);
        thread::Builder::new()
            .name("snowfairy-pty-reader".into())
            .spawn(move || {
                let mut buffer = [0; 4096];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => match reader_output.0.lock() {
                            Ok(mut output) => {
                                output.append(&buffer[..n], OUTPUT_CAPACITY);
                                reader_output.1.notify_all();
                            }
                            Err(_) => return,
                        },
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::UnexpectedEof
                            ) =>
                        {
                            break;
                        }
                        Err(e) => {
                            if let Ok(mut output) = reader_output.0.lock() {
                                output.error = Some(e.to_string());
                            }
                            break;
                        }
                    }
                }
                if let Ok(mut output) = reader_output.0.lock() {
                    output.done = true;
                    reader_output.1.notify_all();
                }
            })
            .map_err(error)?;
        let (input, receiver) = mpsc::sync_channel::<Vec<u8>>(16);
        let writer_output = Arc::clone(&output);
        thread::Builder::new()
            .name("snowfairy-pty-writer".into())
            .spawn(move || {
                for bytes in receiver {
                    if let Err(error) = writer.write_all(&bytes).and_then(|_| writer.flush()) {
                        if let Ok(mut output) = writer_output.0.lock() {
                            output.write_error = Some(error.to_string());
                            writer_output.1.notify_all();
                        }
                        break;
                    }
                }
            })
            .map_err(error)?;
        let session = Arc::new(Session {
            owner: owner.clone(),
            cwd: PathBuf::from(&command.cwd),
            process: Mutex::new(process),
            output,
            input,
            attachments: Mutex::new(BTreeSet::new()),
        });
        let mut sessions = self.sessions.lock().map_err(error)?;
        if sessions.contains_key(&id) {
            return Err(PtyError("PTY identifier collision".into()));
        }
        sessions.insert(id.clone(), session);
        reservation.committed = true;
        Ok(id)
    }

    fn attach(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: PtyAttachmentId,
    ) -> Result<(), PtyError> {
        if attachment.0.is_empty() || attachment.0.len() > 256 {
            return Err(PtyError("invalid PTY attachment".into()));
        }
        let sessions = self.sessions.lock().map_err(error)?;
        let session = sessions
            .get(id)
            .filter(|session| &session.owner == owner)
            .ok_or_else(|| PtyError("PTY session not found".into()))?;
        session
            .attachments
            .lock()
            .map_err(error)?
            .insert(attachment);
        Ok(())
    }

    fn detach(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: &PtyAttachmentId,
    ) -> Result<(), PtyError> {
        let sessions = self.sessions.lock().map_err(error)?;
        let session = sessions
            .get(id)
            .filter(|session| &session.owner == owner)
            .ok_or_else(|| PtyError("PTY session not found".into()))?;
        session
            .attachments
            .lock()
            .map_err(error)?
            .remove(attachment);
        session.output.1.notify_all();
        Ok(())
    }

    fn write(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: &PtyAttachmentId,
        data: &[u8],
    ) -> Result<(), PtyError> {
        if data.len() > MAX_TRANSFER {
            return Err(PtyError("PTY input limit exceeded".into()));
        }
        let session = self.session(owner, id)?;
        let _attachment = session.require_attachment(attachment)?;
        session.input.try_send(data.to_vec()).map_err(|error| {
            PtyError(
                match error {
                    mpsc::TrySendError::Full(_) => "PTY input queue is full",
                    mpsc::TrySendError::Disconnected(_) => "PTY input is closed",
                }
                .into(),
            )
        })
    }

    fn resize(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: &PtyAttachmentId,
        size: PtySize,
    ) -> Result<(), PtyError> {
        if !valid_size(size) {
            return Err(PtyError("invalid PTY size".into()));
        }
        let session = self.session(owner, id)?;
        let _attachment = session.require_attachment(attachment)?;
        session
            .process
            .lock()
            .map_err(error)?
            .master
            .as_ref()
            .ok_or_else(|| PtyError("PTY session has exited".into()))?
            .resize(NativeSize {
                rows: size.rows,
                cols: size.columns,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(error)
    }

    fn read(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: &PtyAttachmentId,
        from: u64,
        limit: usize,
    ) -> Result<PtyOutput, PtyError> {
        let session = self.session(owner, id)?;
        let _attachment = session.require_attachment(attachment)?;
        let exit = session.process.lock().map_err(error)?.refresh_exit()?;
        let output = session.output.0.lock().map_err(error)?;
        let mut result = output.read(from, limit)?;
        if output.done && result.next == output.next {
            result.exited = exit;
        }
        Ok(result)
    }

    fn wait_read(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: &PtyAttachmentId,
        from: u64,
        limit: usize,
        timeout_ms: u64,
    ) -> Result<PtyOutput, PtyError> {
        if limit == 0 || limit > MAX_TRANSFER || timeout_ms > 30_000 {
            return Err(PtyError("invalid PTY output limit or timeout".into()));
        }
        let session = self.session(owner, id)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        loop {
            drop(session.require_attachment(attachment)?);
            session.process.lock().map_err(error)?.refresh_exit()?;
            let output = session.output.0.lock().map_err(error)?;
            if from > output.next {
                return Err(PtyError("invalid PTY output offset".into()));
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if output.next != from
                || output.done
                || output.write_error.is_some()
                || remaining.is_zero()
            {
                break;
            }
            // detach を確認できるよう、待機中は attachment lock を保持しない。
            let (output, _) = session
                .output
                .1
                .wait_timeout(output, remaining.min(std::time::Duration::from_millis(100)))
                .map_err(error)?;
            drop(output);
        }
        self.read(owner, id, attachment, from, limit)
    }

    fn kill(
        &self,
        owner: &PtyOwnerId,
        id: &PtySessionId,
        attachment: &PtyAttachmentId,
    ) -> Result<(), PtyError> {
        let session = self.session(owner, id)?;
        let _attachment = session.require_attachment(attachment)?;
        let mut process = session.process.lock().map_err(error)?;
        process.terminate_tree()
    }

    fn forget(&self, owner: &PtyOwnerId, id: &PtySessionId) -> Result<(), PtyError> {
        let mut sessions = self.sessions.lock().map_err(error)?;
        let session = sessions
            .get(id)
            .filter(|session| &session.owner == owner)
            .ok_or_else(|| PtyError("PTY session not found".into()))?;
        let attachments = session.attachments.lock().map_err(error)?;
        if !attachments.is_empty() {
            return Err(PtyError("PTY session is still attached".into()));
        }
        let mut process = session.process.lock().map_err(error)?;
        if process.refresh_exit()?.is_none() {
            return Err(PtyError("PTY session is still running".into()));
        }
        drop(process);
        let output = session.output.0.lock().map_err(error)?;
        if !output.done {
            return Err(PtyError("PTY output is still open".into()));
        }
        drop(output);
        drop(attachments);
        sessions.remove(id);
        self.count.fetch_sub(1, Ordering::AcqRel);
        Ok(())
    }
}
