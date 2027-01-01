//! The parts that call Windows.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_END,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn failed(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

/// Closed when dropped.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: The handle is valid and owned by this value.
        unsafe { CloseHandle(self.0) };
    }
}

/// Everything that a test starts, including what the game starts. All of it ends when this is dropped, even if this
/// program crashes, because Windows then closes the only handle.
pub struct Job(Handle);

impl Job {
    pub fn new() -> Result<Self, String> {
        // SAFETY: The structure is as large as the size that is given.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(failed("CreateJobObject"));
            }
            let job = Self(Handle(job));
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ) == 0
            {
                return Err(failed("SetInformationJobObject"));
            }
            Ok(job)
        }
    }

    /// Starts a program that cannot leave the job. It gets only the given environment, and no window for its console.
    pub fn start(
        &self,
        exe: &Path,
        arguments: &str,
        folder: &Path,
        environment: &[(OsString, OsString)],
        output: Option<&File>,
    ) -> Result<Process, String> {
        let mut block: Vec<u16> = Vec::new();
        for (name, value) in environment {
            block.extend(name.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        let mut command = OsString::from("\"");
        command.push(exe);
        command.push("\" ");
        command.push(arguments);
        let mut command = wide(command);
        // SAFETY: All pointers are to values that live until the end of the call.
        unsafe {
            let mut startup: STARTUPINFOW = std::mem::zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            if let Some(file) = output {
                let handle = file.as_raw_handle();
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
                startup.dwFlags = STARTF_USESTDHANDLES;
                startup.hStdOutput = handle;
                startup.hStdError = handle;
            }
            let mut info: PROCESS_INFORMATION = std::mem::zeroed();
            if CreateProcessW(
                wide(exe).as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                i32::from(output.is_some()),
                CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                block.as_ptr().cast(),
                wide(folder).as_ptr(),
                &startup,
                &mut info,
            ) == 0
            {
                return Err(failed("CreateProcess"));
            }
            let (process, thread) = (Process(Handle(info.hProcess)), Handle(info.hThread));
            if AssignProcessToJobObject(self.0.0, info.hProcess) == 0 {
                let error = failed("AssignProcessToJobObject");
                TerminateProcess(info.hProcess, 1);
                return Err(error);
            }
            ResumeThread(thread.0);
            Ok(process)
        }
    }

    /// The process IDs and the names of the programs that are running.
    pub fn processes(&self) -> Vec<(u32, String)> {
        const MOST: usize = 64;
        #[repr(C)]
        struct List {
            assigned: u32,
            count: u32,
            ids: [usize; MOST],
        }
        // SAFETY: List has the layout of JOBOBJECT_BASIC_PROCESS_ID_LIST with room for more IDs.
        let ids = unsafe {
            let mut list: List = std::mem::zeroed();
            QueryInformationJobObject(
                self.0.0,
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                size_of::<List>() as u32,
                null_mut(),
            );
            list.ids[..(list.count as usize).min(MOST)].to_vec()
        };
        ids.into_iter()
            .map(|id| (id as u32, name_of(id as u32).unwrap_or_default()))
            .collect()
    }

    pub fn stop(&self) {
        // SAFETY: The handle is valid.
        unsafe { TerminateJobObject(self.0.0, 1) };
    }
}

/// The file name of a running program in lowercase.
fn name_of(id: u32) -> Option<String> {
    // SAFETY: The size of the buffer is given, and changed to the length of the path.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            return None;
        }
        let process = Handle(process);
        let mut buffer = [0; 1024];
        let mut length = buffer.len() as u32;
        if QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut length) == 0 {
            return None;
        }
        let path = PathBuf::from(OsString::from_wide(&buffer[..length as usize]));
        Some(path.file_name()?.to_string_lossy().to_lowercase())
    }
}

pub struct Process(Handle);

impl Process {
    /// Waits for the given time at most, and returns the exit code if the process has ended.
    pub fn ended(&self, wait: Duration) -> Option<u32> {
        // SAFETY: The handle is valid.
        unsafe {
            if WaitForSingleObject(self.0.0, wait.as_millis() as u32) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0;
            GetExitCodeProcess(self.0.0, &mut code);
            Some(code)
        }
    }
}

/// Whether `matches` is true for any window of the process.
fn any_window(process: u32, matches: fn(HWND) -> bool) -> bool {
    struct Search {
        process: u32,
        matches: fn(HWND) -> bool,
        found: bool,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> i32 {
        // SAFETY: EnumWindows passes the pointer that it was given.
        unsafe {
            let search = &mut *(search as *mut Search);
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            search.found |= owner == search.process && (search.matches)(window);
        }
        1
    }
    let mut search = Search {
        process,
        matches,
        found: false,
    };
    // SAFETY: The function above is only called during this call.
    unsafe { EnumWindows(Some(look), (&raw mut search) as LPARAM) };
    search.found
}

/// Whether the process shows a window.
pub fn has_window(process: u32) -> bool {
    // SAFETY: Takes any handle.
    any_window(process, |window| unsafe { IsWindowVisible(window) != 0 })
}

/// Whether the process has not answered Windows for about 5 seconds. Windows may hide such a window and show a copy of
/// it, so this does not ask if it is visible.
pub fn is_hung(process: u32) -> bool {
    // SAFETY: Takes any handle.
    any_window(process, |window| unsafe { IsHungAppWindow(window) != 0 })
}

/// Whether the user is playing: any program that is named like a game, such as th11.exe or th128.exe.
pub fn game_is_running() -> bool {
    // SAFETY: The structure has its size in it.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            return false;
        }
        let all = Handle(all);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(all.0, &mut entry);
        while more != 0 {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            if looks_like_a_game(&name) {
                return true;
            }
            more = Process32NextW(all.0, &mut entry);
        }
        false
    }
}

fn looks_like_a_game(name: &str) -> bool {
    let name = name.trim_end_matches('\0').to_lowercase();
    let number = name.strip_prefix("th").map(|rest| {
        rest.bytes()
            .take_while(u8::is_ascii_digit)
            .collect::<Vec<_>>()
            .len()
    });
    number.is_some_and(|digits| digits >= 2) || name.starts_with("東方")
}

/// With the rights of an administrator, so would be everything that is tested.
pub fn is_elevated() -> bool {
    // SAFETY: The structure is as large as the size that is given.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return true;
        }
        let token = Handle(token);
        let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
        let mut size = 0;
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        ) == 0
            || elevation.TokenIsElevated != 0
    }
}

/// False if this program is running already. The mutex stays until the process ends.
pub fn is_only_instance() -> bool {
    // SAFETY: The name lives until the end of the call.
    unsafe {
        let mutex = CreateMutexW(null(), 0, wide("Local\\subrose-runner").as_ptr());
        !mutex.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Asks the person at the PC. No answer in time counts as no.
/// The answer that allows something is not the default, and has no letter that could be pressed by accident while
/// typing in another window.
pub fn approve(title: &str, text: &str, wait: Duration) -> bool {
    let (title, text) = (wide(title), wide(text));
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        // SAFETY: The texts live until the end of the call.
        let answer = unsafe {
            let _ = tell.send(Err(GetCurrentThreadId()));
            MessageBoxW(
                null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONWARNING | MB_TOPMOST,
            )
        };
        let _ = tell.send(Ok(answer == IDOK));
    });
    let Ok(Err(thread)) = told.recv() else {
        return false;
    };
    match told.recv_timeout(wait) {
        Ok(answer) => answer == Ok(true),
        Err(_) => {
            unsafe extern "system" fn close(window: HWND, _: LPARAM) -> i32 {
                // SAFETY: The window is valid during the call.
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
                1
            }
            // SAFETY: The function above is only called during this call.
            unsafe { EnumThreadWindows(thread, Some(close), 0) };
            false
        }
    }
}

/// Nobody touches the PC during a long test, so Windows would turn off the display and sleep. Only for the thread that
/// makes this, until it is dropped.
pub struct Awake;

impl Awake {
    pub fn new() -> Self {
        // SAFETY: Takes no pointers. If it fails, the PC behaves as usual.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
        };
        Self
    }
}

impl Default for Awake {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: Takes no pointers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// Ctrl+Alt+End stops the tests, whatever window is active. The key is free again when this is dropped.
pub struct StopKey {
    pressed: Arc<AtomicBool>,
    thread: u32,
}

impl StopKey {
    pub fn new() -> Result<Self, String> {
        let pressed = Arc::new(AtomicBool::new(false));
        let set = Arc::clone(&pressed);
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            // SAFETY: The message lives as long as the loop.
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                // Makes the queue of this thread, so that the message that ends the loop cannot get lost.
                PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
                let keys = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
                if RegisterHotKey(null_mut(), 1, keys, u32::from(VK_END)) == 0 {
                    let _ = tell.send(Err(failed("RegisterHotKey")));
                    return;
                }
                let _ = tell.send(Ok(GetCurrentThreadId()));
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    if message.message == WM_HOTKEY {
                        set.store(true, Ordering::Relaxed);
                    }
                }
                UnregisterHotKey(null_mut(), 1);
            }
        });
        let thread = told.recv().map_err(|e| e.to_string())??;
        Ok(Self { pressed, thread })
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed.load(Ordering::Relaxed)
    }
}

impl Drop for StopKey {
    fn drop(&mut self) {
        // SAFETY: Takes no pointers.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn cmd() -> PathBuf {
        PathBuf::from(std::env::var_os("ComSpec").unwrap())
    }

    fn environment() -> Vec<(OsString, OsString)> {
        ["SystemRoot", "PATH"]
            .iter()
            .filter_map(|n| Some((n.into(), std::env::var_os(n)?)))
            .chain([("ONLY_THIS".into(), "value".into())])
            .collect()
    }

    #[test]
    fn games_are_recognized() {
        for name in [
            "th11.exe",
            "TH10.exe",
            "th128.exe",
            "th06nc.exe",
            "東方紅魔郷.exe",
        ] {
            assert!(looks_like_a_game(name), "{name}");
        }
        for name in [
            "thprac.v2.3.1.1.exe",
            "thcrap_loader.exe",
            "th1.exe",
            "explorer.exe",
        ] {
            assert!(!looks_like_a_game(name), "{name}");
        }
    }

    #[test]
    fn output_environment_and_exit_code() {
        let folder = std::env::temp_dir();
        let path = folder.join(format!("subrose-runner-output-{}", std::process::id()));
        let job = Job::new().unwrap();
        let process = job
            .start(
                &cmd(),
                "/c echo %ONLY_THIS%[%USERNAME%]& exit 7",
                &folder,
                &environment(),
                Some(&File::create(&path).unwrap()),
            )
            .unwrap();
        assert_eq!(process.ended(Duration::from_secs(20)), Some(7));
        let text = std::fs::read_to_string(&path).unwrap();
        // A variable that is not set stays as it is.
        assert_eq!(text.trim(), "value[%USERNAME%]");
        std::fs::remove_file(path).unwrap();
    }

    /// In one test, because both would see the windows of the same process.
    #[test]
    fn a_window_that_does_not_answer_is_noticed() {
        let id = std::process::id();
        let open = |answers: bool| {
            let (ready, wait) = mpsc::channel();
            let (end, ended) = mpsc::channel::<()>();
            let thread = thread::spawn(move || {
                // SAFETY: A window of a class of Windows, which is destroyed by the same thread.
                unsafe {
                    let class = wide("STATIC");
                    let window = CreateWindowExW(
                        0,
                        class.as_ptr(),
                        class.as_ptr(),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        0,
                        0,
                        100,
                        100,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        null(),
                    );
                    assert!(!window.is_null());
                    ready.send(()).unwrap();
                    let mut message: MSG = std::mem::zeroed();
                    while ended.recv_timeout(Duration::from_millis(50)).is_err() {
                        while answers
                            && PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0
                        {
                            DispatchMessageW(&message);
                        }
                    }
                    DestroyWindow(window);
                }
            });
            wait.recv().unwrap();
            (end, thread)
        };
        for answers in [true, false] {
            let (end, thread) = open(answers);
            assert!(has_window(id));
            let since = Instant::now();
            while !is_hung(id) && since.elapsed() < Duration::from_secs(9) {
                thread::sleep(Duration::from_millis(100));
            }
            let hung = is_hung(id);
            end.send(()).unwrap();
            thread.join().unwrap();
            assert_eq!(hung, !answers);
        }
    }

    /// What the program has started must end too, although its parent has ended before.
    #[test]
    fn nothing_is_left_when_the_job_is_stopped() {
        for drop_it in [false, true] {
            let job = Job::new().unwrap();
            let arguments = "/c start /b cmd /c pause";
            let folder = std::env::temp_dir();
            let outer = job
                .start(&cmd(), "/k pause", &folder, &environment(), None)
                .unwrap();
            job.start(&cmd(), arguments, &folder, &environment(), None)
                .unwrap();
            let ids: Vec<u32> = job.processes().iter().map(|(id, _)| *id).collect();
            assert!(!ids.is_empty());
            if drop_it {
                drop(job);
            } else {
                job.stop();
                let since = Instant::now();
                while !job.processes().is_empty() {
                    assert!(since.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(50));
                }
            }
            assert!(outer.ended(Duration::from_secs(10)).is_some());
        }
    }
}
