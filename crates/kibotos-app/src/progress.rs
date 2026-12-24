//! The progress window for long operations.
//!
//! The worker thread never talks to this window: it only updates the
//! atomic counters in `Control`. A 100 ms timer here reads them, so
//! progress costs nothing per file or per chunk. The window appears only
//! if the operation is still running after 300 ms, so quick extractions do
//! not flash a window. Cancel, Esc or closing the window request
//! cancellation; the worker stops at its next chunk.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kibotos_core::Control;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::{PBM_SETPOS, PBM_SETRANGE32, PBM_SETSTATE, PBST_NORMAL, PBST_PAUSED, PROGRESS_CLASSW};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use crate::popup::{self, Popup};
use crate::strings::{self, t};

const TIMER: usize = 1;
const SHOW_AFTER_MS: u128 = 300;
const ID_PAUSE: i32 = 100;

/// What the window is showing, for the question asked before cancelling.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Files are being written to a folder: cancelling leaves them there.
    Extract,
    /// A new archive: cancelling deletes the unfinished one.
    Create,
    /// Changing an archive: cancelling leaves the original as it was.
    Update,
    /// Nothing is left behind (hashing, opening a file, a check).
    Other,
}

struct State {
    popup: Popup,
    bar: HWND,
    detail: HWND,
    /// Elapsed and remaining time.
    times: HWND,
    button: HWND,
    pause: HWND,
    ctl: Arc<Control>,
    kind: Kind,
    title: String,
    started: Instant,
    /// Time spent paused, not counted as elapsed (nor in the speed).
    paused_total: Duration,
    paused_at: Option<Instant>,
    shown: bool,
    cancelling: bool,
}

thread_local! {
    static CURRENT: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The open progress window, for `IsDialogMessage` in the message loop.
pub fn current() -> Option<HWND> {
    CURRENT.with(|c| c.borrow().as_ref().map(|s| s.popup.hwnd))
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER => {
                tick();
                LRESULT(0)
            }
            WM_COMMAND if (wp.0 & 0xFFFF) as i32 == ID_PAUSE => {
                toggle_pause();
                LRESULT(0)
            }
            // Cancelar, Esc and the close button all ask first.
            WM_COMMAND if (wp.0 & 0xFFFF) as i32 == IDCANCEL.0 => {
                confirm_cancel();
                LRESULT(0)
            }
            WM_CLOSE => {
                confirm_cancel();
                LRESULT(0)
            }
            // Windows is shutting down or signing out: say why it should
            // wait. If the user forces it anyway, stop cleanly (the worker
            // removes the file it was writing) before the process ends.
            WM_QUERYENDSESSION => {
                let busy = CURRENT.with(|c| c.borrow().as_ref().is_some_and(|s| !s.cancelling));
                if busy {
                    let _ = ShutdownBlockReasonCreate(hwnd, &HSTRING::from(t::SHUTDOWN_REASON));
                    return LRESULT(0);
                }
                LRESULT(1)
            }
            WM_ENDSESSION if wp.0 != 0 => {
                if let Some(ctl) = CURRENT.with(|c| c.borrow().as_ref().map(|s| s.ctl.clone())) {
                    ctl.cancel();
                    std::thread::sleep(Duration::from_millis(1500));
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Asks before cancelling. The work is paused while the question is open,
/// so nothing more is written while the user decides; "Seguir trabajando"
/// (the default, also Esc) resumes it as it was.
fn confirm_cancel() {
    let Some((hwnd, ctl, kind, title, was_paused)) = CURRENT.with(|c| {
        let c = c.borrow();
        let s = c.as_ref().filter(|s| !s.cancelling)?;
        Some((s.popup.hwnd, s.ctl.clone(), s.kind, s.title.clone(), s.ctl.is_paused()))
    }) else {
        return;
    };
    ctl.pause();
    let (main, text) = match kind {
        Kind::Extract => (t::CANCEL_EXTRACT_MAIN, t::CANCEL_EXTRACT_TEXT),
        Kind::Create => (t::CANCEL_CREATE_MAIN, t::CANCEL_CREATE_TEXT),
        Kind::Update => (t::CANCEL_UPDATE_MAIN, t::CANCEL_UPDATE_TEXT),
        Kind::Other => (t::CANCEL_OTHER_MAIN, ""),
    };
    const YES: i32 = 100;
    let choice = crate::dialogs::choose(hwnd, &title, main, text, &[(IDCANCEL.0, t::KEEP_WORKING), (YES, t::CANCEL_YES)]);
    if choice == YES {
        request_cancel(&ctl);
    } else if !was_paused {
        ctl.resume();
    }
}

/// Asks, from the main window, to cancel what this window shows (as its
/// Cancelar button would).
pub fn ask_cancel() {
    confirm_cancel();
}

/// Cancels the work the user was asked about. It may have ended while the
/// question was open, and the window may show the next one by now, which
/// nobody asked about.
fn request_cancel(ctl: &Arc<Control>) {
    // Cancelling also ends a pause (the worker must reach its next
    // checkpoint to stop).
    ctl.cancel();
    let Some((detail, button, pause)) = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let s = c.as_mut().filter(|s| Arc::ptr_eq(&s.ctl, ctl))?;
        s.cancelling = true;
        Some((s.detail, s.button, s.pause))
    }) else {
        return;
    };
    unsafe {
        let _ = SetWindowTextW(detail, &HSTRING::from(t::PROGRESS_CANCELLING));
        let _ = EnableWindow(button, false);
        let _ = EnableWindow(pause, false);
    }
}

/// "Pausar" / "Reanudar": the worker waits at its next checkpoint (every
/// data chunk), and the bar turns yellow, as Windows shows a paused copy.
fn toggle_pause() {
    let Some((bar, pause, paused)) = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let s = c.as_mut()?;
        if s.cancelling {
            return None;
        }
        let paused = !s.ctl.is_paused();
        if paused {
            s.ctl.pause();
            s.paused_at = Some(Instant::now());
        } else {
            s.ctl.resume();
            if let Some(at) = s.paused_at.take() {
                s.paused_total += at.elapsed();
            }
        }
        Some((s.bar, s.pause, paused))
    }) else {
        return;
    };
    unsafe {
        let _ = SetWindowTextW(pause, &HSTRING::from(if paused { t::RESUME } else { t::PAUSE }));
        let state = if paused { PBST_PAUSED } else { PBST_NORMAL };
        SendMessageW(bar, PBM_SETSTATE, Some(WPARAM(state as usize)), None);
    }
    tick();
}

fn tick() {
    let Some((hwnd, bar, detail, times, show, pos, text, time_text)) = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let s = c.as_mut()?;
        let show = !s.shown && s.started.elapsed().as_millis() >= SHOW_AFTER_MS;
        // Working time only: pauses are left out.
        let pausing = s.paused_at.map_or(Duration::ZERO, |at| at.elapsed());
        let elapsed = s.started.elapsed().saturating_sub(s.paused_total + pausing);
        s.shown |= show;
        let p = s.ctl.progress();
        // Bytes when sizes are known, otherwise entry count.
        let fraction = if p.bytes_total > 0 {
            p.bytes_done as f64 / p.bytes_total as f64
        } else if p.entries_total > 0 {
            p.entries_done as f64 / p.entries_total as f64
        } else {
            0.0
        };
        let fraction = fraction.clamp(0.0, 1.0);
        let pos = (fraction * 1000.0) as u64;
        // Average speed so far; too early or too little done says nothing.
        let secs = elapsed.as_secs_f64();
        let remaining = (secs >= 1.0 && fraction >= 0.01).then(|| (secs * (1.0 - fraction) / fraction).ceil() as u64);
        let time_text = strings::progress_times(elapsed.as_secs(), remaining);
        let rate = p.bytes_done as f64 / elapsed.as_secs_f64().max(0.001);
        let text = if s.cancelling {
            t::PROGRESS_CANCELLING.to_string()
        } else if s.paused_at.is_some() {
            let detail = strings::progress_detail(p.entries_done, p.entries_total, p.bytes_done, p.bytes_total, rate);
            format!("{}  ·  {detail}", t::PROGRESS_PAUSED)
        } else if p.entries_total == 0 {
            t::PROGRESS_PREPARING.to_string()
        } else {
            strings::progress_detail(p.entries_done, p.entries_total, p.bytes_done, p.bytes_total, rate)
        };
        Some((s.popup.hwnd, s.bar, s.detail, s.times, show, pos, text, time_text))
    }) else {
        return;
    };
    unsafe {
        SendMessageW(bar, PBM_SETPOS, Some(WPARAM(pos as usize)), None);
        let _ = SetWindowTextW(detail, &HSTRING::from(text));
        let _ = SetWindowTextW(times, &HSTRING::from(time_text));
        if show {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        }
    }
}

/// Shows the window now (e.g. before asking a question on top of it) and
/// returns it.
pub fn show_now() -> Option<HWND> {
    let hwnd = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let s = c.as_mut()?;
        s.shown = true;
        Some(s.popup.hwnd)
    })?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    Some(hwnd)
}

/// Creates the (initially hidden) progress window. With no owner it is a
/// normal top-level window with a taskbar button (context-menu modes).
pub fn open(owner: Option<HWND>, kind: Kind, title: &str, heading: &str, ctl: Arc<Control>) {
    close();
    let window = popup::Kind { class: w!("KibotosProgress"), proc, width: 480, height: 198 };
    let Some(p) = Popup::new(owner.unwrap_or_default(), &window, title) else { return };
    let s = |v| p.px(v);
    let (cw, bw) = (p.inner_width, s(100));
    let line = |text, style, y| p.add(popup::LABEL, text, style, (s(14), y, cw - s(28), s(20)), 0);
    line(heading, popup::SS_PATHELLIPSIS, s(12));
    const PBS_SMOOTH: u32 = 0x01;
    let bar = p.add(PROGRESS_CLASSW, "", PBS_SMOOTH, (s(14), s(40), cw - s(28), s(18)), 0);
    let detail = line(t::PROGRESS_PREPARING, popup::SS_ENDELLIPSIS, s(68));
    let times = line("", popup::SS_ENDELLIPSIS, s(90));
    let pause = p.add(popup::BUTTON, t::PAUSE, popup::TAB, (cw - 2 * bw - s(22), s(122), bw, s(28)), ID_PAUSE);
    let button = p.add(popup::BUTTON, t::CANCEL, popup::TAB, (cw - bw - s(14), s(122), bw, s(28)), IDCANCEL.0);
    unsafe {
        SendMessageW(bar, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(1000)));
        SetTimer(Some(p.hwnd), TIMER, 100, None);
    }
    CURRENT.with(|c| {
        *c.borrow_mut() = Some(State {
            popup: p,
            bar,
            detail,
            times,
            button,
            pause,
            ctl,
            kind,
            title: title.to_owned(),
            started: Instant::now(),
            shown: false,
            cancelling: false,
            paused_total: Duration::ZERO,
            paused_at: None,
        })
    });
}

/// Closes the progress window, if any.
pub fn close() {
    if let Some(s) = CURRENT.with(|c| c.borrow_mut().take()) {
        unsafe {
            let _ = KillTimer(Some(s.popup.hwnd), TIMER);
            let _ = ShutdownBlockReasonDestroy(s.popup.hwnd);
        }
    }
}
