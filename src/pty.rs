//! Win32 plumbing. The UI never performs blocking pipe I/O, waits for a child,
//! or closes an HPCON. The reader stays alive while ClosePseudoConsole drains.
use std::collections::{BTreeMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows_sys::Win32::Foundation::{
    ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE, WAIT_FAILED, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::*;

use crate::shell::Launch;

// One maximum-size clipboard payload (8 Mi UTF-16 units converted to UTF-8)
// must fit, including bracketed-paste delimiters. Charge small packets for
// queue overhead too. A blocked writer must never block the window thread.
const INPUT_BUDGET: usize = 25 * 1024 * 1024;
const PACKET_COST: usize = 256;

#[derive(Clone)]
pub struct Input {
    tx: mpsc::Sender<Option<Vec<u8>>>,
    pending: Arc<AtomicUsize>,
}

impl From<mpsc::Sender<Option<Vec<u8>>>> for Input {
    fn from(tx: mpsc::Sender<Option<Vec<u8>>>) -> Self {
        Self {
            tx,
            pending: Arc::default(),
        }
    }
}

pub struct Reservation<'a> {
    queue: &'a Input,
    charge: usize,
}

impl Input {
    pub fn reserve(&self, len: usize) -> Option<Reservation<'_>> {
        let charge = len.checked_add(PACKET_COST)?;
        self.pending
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(charge)
                    .filter(|&next| next <= INPUT_BUDGET)
            })
            .ok()?;
        Some(Reservation {
            queue: self,
            charge,
        })
    }

    fn written(&self, len: usize) {
        self.pending.fetch_sub(len + PACKET_COST, Ordering::Relaxed);
    }
}

impl Reservation<'_> {
    pub fn send(mut self, bytes: Vec<u8>) -> bool {
        debug_assert_eq!(self.charge, bytes.len() + PACKET_COST);
        if self.queue.tx.send(Some(bytes)).is_ok() {
            // The writer now owns the reservation until write_all finishes.
            self.charge = 0;
            true
        } else {
            false
        }
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.charge != 0 {
            self.queue.pending.fetch_sub(self.charge, Ordering::Relaxed);
        }
    }
}

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

// Windows C command-line rules. The executable is also supplied as lpApplicationName.
fn quote(s: &str) -> String {
    // wsl.exe parses its options before Windows argument unquoting.
    if !s.is_empty() && !s.contains([' ', '\t', '\n', '\r', '"']) {
        return s.to_owned();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in s.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            slashes = 2 * slashes + 1;
        }
        out.extend(std::iter::repeat_n('\\', slashes));
        out.push(c);
        slashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

fn environment(overrides: &[(String, String)]) -> Vec<u16> {
    // Windows keys are case insensitive. Keep original spellings and non-Unicode values.
    let vars = std::env::vars_os().chain(overrides.iter().map(|(k, v)| (k.into(), v.into())));
    let mut sorted = BTreeMap::new();
    for (key, value) in vars {
        sorted.insert(key.to_string_lossy().to_uppercase(), (key, value));
    }
    let mut block = Vec::new();
    for (key, value) in sorted.into_values() {
        block.extend(key.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

fn pipe() -> io::Result<(File, File)> {
    let mut read = null_mut();
    let mut write = null_mut();
    // SAFETY: CreatePipe creates two non-inheritable handles, each adopted once.
    unsafe {
        if CreatePipe(&mut read, &mut write, null(), 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((File::from_raw_handle(read), File::from_raw_handle(write)))
    }
}

fn event() -> io::Result<OwnedHandle> {
    // SAFETY: unnamed auto-reset event, uniquely owned on success.
    unsafe {
        let handle = CreateEventW(null(), 0, 0, null());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

pub struct Control {
    stop: OwnedHandle,
    resize: OwnedHandle,
    sync: OwnedHandle,
    pid: AtomicU32,
    size: Mutex<ConsoleSize>,
    resized: Condvar,
}

struct ConsoleSize {
    requested: (u16, u16),
    repaint_due: Option<Instant>,
}

impl Control {
    pub fn new(cols: u16, rows: u16) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            stop: event()?,
            resize: event()?,
            sync: event()?,
            pid: AtomicU32::new(0),
            size: Mutex::new(ConsoleSize {
                requested: (cols, rows),
                repaint_due: None,
            }),
            resized: Condvar::new(),
        }))
    }

    pub fn shell_pid(&self) -> u32 {
        self.pid.load(Ordering::Acquire)
    }

    fn dimensions(&self) -> COORD {
        let (cols, rows) = self.size.lock().unwrap().requested;
        COORD {
            X: cols as i16,
            Y: rows as i16,
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        *self.size.lock().unwrap() = ConsoleSize {
            requested: (cols, rows),
            repaint_due: Some(Instant::now() + Duration::from_millis(40)),
        };
        // SAFETY: these events live as long as the shared Control.
        unsafe {
            SetEvent(self.resize.as_raw_handle());
        }
    }

    pub fn stop(&self) {
        unsafe {
            SetEvent(self.stop.as_raw_handle());
        }
    }

    pub fn watch_sync(&self) {
        // SAFETY: the owning control outlives this signal.
        unsafe {
            SetEvent(self.sync.as_raw_handle());
        }
    }

    fn wait_for_resize(&self) {
        // ResizePseudoConsole returns before the old screen has been repainted.
        // Let the reader process that output before an immediate command can
        // scroll it again. An idle PTY may send nothing, so bound the wait.
        let size = self.size.lock().unwrap();
        if let Some(deadline) = size.repaint_due {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _ = self
                .resized
                .wait_timeout_while(size, remaining, |s| s.repaint_due.is_some());
        }
    }

    fn output_received(&self) {
        if self.size.lock().unwrap().repaint_due.take().is_some() {
            self.resized.notify_one();
        }
    }
}

/// One snapshot per batch of task checks, shared by all panes. Keep only IDs.
#[derive(Default)]
pub struct Processes {
    live: HashSet<u32>,
    parents: HashSet<u32>,
    complete: bool,
}

impl Processes {
    pub fn snapshot() -> Self {
        let mut processes = Self::default();
        // SAFETY: the snapshot is owned until enumeration finishes. Toolhelp
        // writes to a caller-sized entry and no pointers escape this block.
        unsafe {
            let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if handle == INVALID_HANDLE_VALUE {
                return processes;
            }
            let snapshot = OwnedHandle::from_raw_handle(handle);
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
            while more != 0 {
                processes.live.insert(entry.th32ProcessID);
                processes.parents.insert(entry.th32ParentProcessID);
                more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
            }
            processes.complete =
                GetLastError() == ERROR_NO_MORE_FILES && !processes.live.is_empty();
        }
        processes
    }

    pub fn has_children(&self, pid: u32) -> bool {
        !self.complete || self.parents.contains(&pid)
    }

    pub fn running(&self, pid: u32) -> bool {
        !self.complete || self.live.contains(&pid)
    }
}

struct Console(HPCON);

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner, created by CreatePseudoConsole.
        unsafe {
            ClosePseudoConsole(self.0);
        }
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new(console: &Console) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: the first call measures the required size. The Vec ensures pointer
        // alignment, is not resized after initialization and outlives CreateProcessW.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
            let ptr = storage.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(ptr, 1, 0, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            let list = Self(storage);
            if UpdateProcThreadAttribute(
                ptr,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.0 as *const _,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(list)
        }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast());
        }
    }
}

fn spawn(console: &Console, launch: &Launch) -> io::Result<(OwnedHandle, u32)> {
    let mut attributes = Attributes::new(console)?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = attributes.0.as_mut_ptr().cast();

    let mut line = OsString::from("\"");
    line.push(&launch.program);
    line.push("\"");
    for arg in &launch.args {
        line.push(" ");
        line.push(quote(arg));
    }
    let mut child = PROCESS_INFORMATION::default();
    let mut line = wide(line);
    let environment = environment(&launch.env);
    // SAFETY: all strings are terminated, the command line is writable, and the
    // two returned handles are adopted exactly once. No parent handles inherited.
    unsafe {
        if CreateProcessW(
            wide(&launch.program).as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            wide(&launch.directory).as_ptr(),
            &startup.StartupInfo,
            &mut child,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        drop(OwnedHandle::from_raw_handle(child.hThread));
        Ok((
            OwnedHandle::from_raw_handle(child.hProcess),
            child.dwProcessId,
        ))
    }
}

fn wait(
    console: &Console,
    child: &OwnedHandle,
    control: &Control,
    mut sync: impl FnMut() -> Option<Instant>,
) -> io::Result<u32> {
    let handles = [
        child.as_raw_handle(),
        control.stop.as_raw_handle(),
        control.resize.as_raw_handle(),
        control.sync.as_raw_handle(),
    ];
    let mut deadline: Option<Instant> = None;
    loop {
        let timeout = deadline.map_or(INFINITE, |at| {
            at.saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(INFINITE - 1))
                .max(1) as u32
        });
        // SAFETY: all handles and the console stay owned throughout the wait.
        unsafe {
            match WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, timeout) {
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    if GetExitCodeProcess(handles[0], &mut code) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    return Ok(code);
                }
                1 => return Ok(0),
                2 => {
                    let hr = ResizePseudoConsole(console.0, control.dimensions());
                    if hr < 0 {
                        return Err(io::Error::from_raw_os_error(hr));
                    }
                }
                3 | WAIT_TIMEOUT => deadline = sync(),
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => return Err(io::Error::other("Unexpected ConPTY wait result")),
            }
        }
    }
}

pub fn run(
    launch: Launch,
    control: Arc<Control>,
    tx: Input,
    rx: mpsc::Receiver<Option<Vec<u8>>>,
    ready: impl FnOnce(Option<String>),
    mut output: impl FnMut(&[u8]) + Send + 'static,
    sync: impl FnMut() -> Option<Instant>,
) -> Result<u32> {
    // The tab may have closed while resolving its startup directory. Consume
    // this auto-reset event only if we are about to return without spawning.
    if unsafe { WaitForSingleObject(control.stop.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
        return Ok(0);
    }
    let (reader, mut input) = pipe()?;
    let (mut out, writer) = pipe()?;
    let mut handle = 0;
    // SAFETY: the pipe ends remain valid until ConPTY has duplicated them.
    let hr = unsafe {
        CreatePseudoConsole(
            control.dimensions(),
            reader.as_raw_handle(),
            writer.as_raw_handle(),
            0,
            &mut handle,
        )
    };
    if hr < 0 {
        bail!("CreatePseudoConsole: {hr:#x}");
    }
    let console = Console(handle);
    drop((reader, writer));
    // Start both pipe workers before launching a child. Thread creation can
    // fail under pressure, and an undrained console may block during close.
    let reader_control = control.clone();
    let reader = thread::Builder::new()
        .name("pty-read".into())
        .spawn(move || {
            let mut buffer = [0u8; 16384];
            while let Ok(n) = out.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                output(&buffer[..n]);
                reader_control.output_received();
            }
        })?;
    let writer_control = control.clone();
    let accounting = tx.clone();
    let closed = Arc::new(AtomicBool::new(false));
    let stop_writing = closed.clone();
    let writer = thread::Builder::new()
        .name("pty-write".into())
        .spawn(move || {
            while let Ok(Some(bytes)) = rx.recv() {
                if stop_writing.load(Ordering::Acquire) {
                    break;
                }
                writer_control.wait_for_resize();
                let result = input.write_all(&bytes);
                accounting.written(bytes.len());
                if result.is_err() {
                    break;
                }
            }
        });
    let writer = match writer {
        Ok(writer) => writer,
        Err(error) => {
            drop(console);
            let _ = reader.join();
            return Err(error.into());
        }
    };
    let mut child = None;
    let status = (|| {
        if unsafe { WaitForSingleObject(control.stop.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
            return Ok(0);
        }
        let (handle, pid) = spawn(&console, &launch)
            .with_context(|| format!("无法启动 {}", launch.program.display()))?;
        let handle = child.insert(handle);
        control.pid.store(pid, Ordering::Release);
        ready(launch.warning);
        Ok(wait(&console, handle, &control, sync)?)
    })();
    control.pid.store(0, Ordering::Release);
    closed.store(true, Ordering::Release);
    let _ = tx.tx.send(None);
    drop(console);
    // ClosePseudoConsole can return before the shell detaches. If the pane
    // closed during CreateProcessW, a just-starting shell can even miss the
    // hangup and hold the output pipe open forever. Give it a grace period
    // while the reader continues to drain, then end only that direct child.
    // SAFETY: this is the original process handle we own, never a reused PID.
    if let Some(child) = child {
        let process = child.as_raw_handle();
        unsafe {
            if WaitForSingleObject(process, 850) == WAIT_TIMEOUT
                && TerminateProcess(process, 1) != 0
            {
                WaitForSingleObject(process, 300);
            }
        }
    }
    let _ = reader.join();
    let _ = writer.join();
    status
}

#[cfg(test)]
#[path = "pty_tests.rs"]
mod tests;
