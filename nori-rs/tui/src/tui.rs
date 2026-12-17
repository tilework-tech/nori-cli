use std::fmt;
use std::io::IsTerminal;
use std::io::Result;
use std::io::Stdout;
use std::io::stdin;
use std::io::stdout;
use std::panic;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use crossterm::Command;
use crossterm::SynchronizedUpdate;
use crossterm::event::DisableBracketedPaste;
use crossterm::event::DisableFocusChange;
use crossterm::event::EnableBracketedPaste;
use crossterm::event::EnableFocusChange;
use crossterm::event::Event;
use crossterm::event::KeyEvent;
use crossterm::event::KeyboardEnhancementFlags;
use crossterm::event::PopKeyboardEnhancementFlags;
use crossterm::event::PushKeyboardEnhancementFlags;
use crossterm::event::TerminalEvent;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::LeaveAlternateScreen;
use crossterm::terminal::supports_keyboard_enhancement;
use ratatui::backend::Backend;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::disable_raw_mode;
use ratatui::crossterm::terminal::enable_raw_mode;
use ratatui::layout::Offset;
use ratatui::text::Line;
use tokio::select;
use tokio_stream::Stream;

use crate::custom_terminal;
use crate::custom_terminal::Terminal as CustomTerminal;
#[cfg(unix)]
use crate::tui::job_control::SUSPEND_KEY;
#[cfg(unix)]
use crate::tui::job_control::SuspendContext;

mod alt_screen;
mod covered_history;
mod input;
#[cfg(unix)]
mod job_control;

/// A type alias for the terminal type used in this application
pub type Terminal = CustomTerminal<CrosstermBackend<Stdout>>;

pub(crate) use covered_history::PlacedLine;

pub fn set_modes() -> Result<()> {
    execute!(stdout(), EnableBracketedPaste)?;

    if let Err(error) = enable_raw_mode() {
        let _ = execute!(stdout(), DisableBracketedPaste);
        return Err(error);
    }
    // Enable keyboard enhancement flags so modifiers for keys like Enter are disambiguated.
    // chat_composer.rs is using a keyboard event listener to enter for any modified keys
    // to create a new line that require this.
    // Some terminals (notably legacy Windows consoles) do not support
    // keyboard enhancement flags. Attempt to enable them, but continue
    // gracefully if unsupported.
    let _ = execute!(
        stdout(),
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
        )
    );

    let _ = execute!(stdout(), EnableFocusChange);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EnableAlternateScroll;

impl Command for EnableAlternateScroll {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        write!(f, "\x1b[?1007h")
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> Result<()> {
        Err(std::io::Error::other(
            "tried to execute EnableAlternateScroll using WinAPI; use ANSI instead",
        ))
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DisableAlternateScroll;

impl Command for DisableAlternateScroll {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        write!(f, "\x1b[?1007l")
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> Result<()> {
        Err(std::io::Error::other(
            "tried to execute DisableAlternateScroll using WinAPI; use ANSI instead",
        ))
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        true
    }
}

/// Restore the terminal to its original state.
/// Inverse of `set_modes`.
pub fn restore() -> Result<()> {
    // Pop may fail on platforms that didn't support the push; ignore errors.
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    let paste = execute!(stdout(), DisableBracketedPaste);
    let _ = execute!(stdout(), DisableFocusChange);
    let raw = disable_raw_mode();
    let _ = execute!(stdout(), crossterm::cursor::Show);
    paste.and(raw)
}

/// Path to the controlling terminal, used for input when stdin is redirected.
#[cfg(unix)]
const CONTROLLING_TERMINAL: &str = "/dev/tty";
#[cfg(windows)]
const CONTROLLING_TERMINAL: &str = "CONIN$";

/// Initialize the terminal (inline viewport; history stays in normal scrollback)
pub fn init() -> Result<Terminal> {
    if !stdout().is_terminal() {
        return Err(std::io::Error::other("stdout is not a terminal"));
    }
    // stdin is allowed to be a pipe so `echo "prompt" | nori` can seed a session.
    // crossterm reads keys from the controlling terminal whenever stdin is not a
    // tty, so the only hard requirement is that one is actually attached.
    if !stdin().is_terminal() {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(CONTROLLING_TERMINAL)
            .map_err(|error| {
                std::io::Error::other(format!(
                    "stdin is not a terminal and no controlling terminal is available: {error}"
                ))
            })?;
    }
    set_modes()?;

    set_panic_hook();

    let backend = CrosstermBackend::new(stdout());
    CustomTerminal::with_options(backend).inspect_err(|_| {
        // The cursor-position query can fail after raw mode was enabled.
        let _ = restore();
    })
}

fn set_panic_hook() {
    let hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic_info| {
        // Ignore any errors as we are already failing. Leaving the alternate
        // screen is harmless when it is not up.
        let _ = execute!(stdout(), DisableAlternateScroll, LeaveAlternateScreen);
        crate::program_status::clear_after_panic();
        let _ = restore();
        hook(panic_info);
    }));
}

#[derive(Debug)]
pub enum TuiEvent {
    Key(KeyEvent),
    Paste(String),
    Draw,
}

pub struct Tui {
    input: input::TerminalInput,
    frame_schedule_tx: tokio::sync::mpsc::UnboundedSender<Instant>,
    draw_tx: tokio::sync::broadcast::Sender<()>,
    pub(crate) terminal: Terminal,
    pending_history_lines: Vec<Line<'static>>,
    covered_history: covered_history::CoveredHistory,
    alt_saved_viewport: Option<ratatui::layout::Rect>,
    alt_screen_nesting: alt_screen::AltScreenNesting,
    #[cfg(unix)]
    suspend_context: SuspendContext,
    // True when overlay alt-screen UI is active
    alt_screen_active: Arc<AtomicBool>,
    // True when terminal/tab is focused; updated internally from crossterm events
    terminal_focused: Arc<AtomicBool>,
    enhanced_keys_supported: bool,
}

#[derive(Clone, Debug)]
pub struct FrameRequester {
    frame_schedule_tx: tokio::sync::mpsc::UnboundedSender<Instant>,
}
impl FrameRequester {
    pub fn schedule_frame(&self) {
        let _ = self.frame_schedule_tx.send(Instant::now());
    }
    pub fn schedule_frame_in(&self, dur: Duration) {
        let _ = self.frame_schedule_tx.send(Instant::now() + dur);
    }
}

#[cfg(test)]
impl FrameRequester {
    /// Create a no-op frame requester for tests.
    pub(crate) fn test_dummy() -> Self {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        FrameRequester {
            frame_schedule_tx: tx,
        }
    }
}

impl Tui {
    pub fn new(terminal: Terminal) -> Self {
        let (frame_schedule_tx, frame_schedule_rx) = tokio::sync::mpsc::unbounded_channel();
        let (draw_tx, _) = tokio::sync::broadcast::channel(1);

        crate::frame_scheduler::spawn_frame_scheduler(frame_schedule_rx, draw_tx.clone());

        // Detect keyboard enhancement support before any EventStream is created so the
        // crossterm poller can acquire its lock without contention.
        let enhanced_keys_supported = supports_keyboard_enhancement().unwrap_or(false);
        // Cache this to avoid contention with the event reader.
        supports_color::on_cached(supports_color::Stream::Stdout);
        let input = input::TerminalInput::default();
        input.request_palette();

        Self {
            input,
            frame_schedule_tx,
            draw_tx,
            terminal,
            pending_history_lines: vec![],
            covered_history: Default::default(),
            alt_saved_viewport: None,
            alt_screen_nesting: Default::default(),
            #[cfg(unix)]
            suspend_context: SuspendContext::new(),
            alt_screen_active: Arc::new(AtomicBool::new(false)),
            terminal_focused: Arc::new(AtomicBool::new(true)),
            enhanced_keys_supported,
        }
    }

    pub fn frame_requester(&self) -> FrameRequester {
        FrameRequester {
            frame_schedule_tx: self.frame_schedule_tx.clone(),
        }
    }

    pub fn enhanced_keys_supported(&self) -> bool {
        self.enhanced_keys_supported
    }

    /// Emit a desktop notification now if the terminal is unfocused.
    /// Returns true if a notification was posted.
    pub fn notify(&mut self, message: impl AsRef<str>) -> bool {
        if !self.terminal_focused.load(Ordering::Relaxed) {
            let _ = execute!(stdout(), PostNotification(message.as_ref().to_string()));
            true
        } else {
            false
        }
    }

    pub fn event_stream(&self) -> Pin<Box<dyn Stream<Item = TuiEvent> + Send + 'static>> {
        let input = self.input.clone();
        let mut draw_rx = self.draw_tx.subscribe();

        // State for tracking how we should resume from ^Z suspend.
        #[cfg(unix)]
        let suspend_context = self.suspend_context.clone();
        #[cfg(unix)]
        let alt_screen_active = self.alt_screen_active.clone();

        let terminal_focused = self.terminal_focused.clone();
        let event_stream = async_stream::stream! {
            loop {
                select! {
                    Some(Ok(event)) = input.next() => {
                        let event = match event {
                            TerminalEvent::Input(event) => event,
                            TerminalEvent::Color { slot, color } => {
                                if input.color_report(slot, color) {
                                    yield TuiEvent::Draw;
                                }
                                continue;
                            }
                            _ => continue,
                        };
                        match event {
                            Event::Key(key_event) => {
                                #[cfg(unix)]
                                if SUSPEND_KEY.is_press(key_event) {
                                    input.release();
                                    if suspend_context.suspend(&alt_screen_active).is_ok() {
                                        input.request_palette();
                                    }
                                    // We continue here after resume.
                                    yield TuiEvent::Draw;
                                    continue;
                                }
                                yield TuiEvent::Key(key_event);
                            }
                            Event::Resize(_, _) => {
                                yield TuiEvent::Draw;
                            }
                            Event::Paste(pasted) => {
                                yield TuiEvent::Paste(pasted);
                            }
                            Event::FocusGained => {
                                terminal_focused.store(true, Ordering::Relaxed);
                                input.request_palette();
                                yield TuiEvent::Draw;
                            }
                            Event::FocusLost => {
                                terminal_focused.store(false, Ordering::Relaxed);
                            }
                            _ => {}
                        }
                    }
                    result = draw_rx.recv() => {
                        match result {
                            Ok(_) => {
                                yield TuiEvent::Draw;
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                // We dropped one or more draw notifications; coalesce to a single draw.
                                yield TuiEvent::Draw;
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                                // Sender dropped; stop emitting draws from this source.
                            }
                        }
                    }
                }
            }
        };
        Box::pin(event_stream)
    }

    /// Enter alternate screen and expand the viewport to full terminal size, saving the current
    /// inline viewport for restoration when leaving.
    ///
    /// Requests nest: while the alternate screen is already up (for example the full-screen
    /// view under a transcript overlay) this only records the request.
    pub fn enter_alt_screen(&mut self) -> Result<()> {
        if !self.alt_screen_nesting.enter() {
            return Ok(());
        }
        let _ = execute!(self.terminal.backend_mut(), EnterAlternateScreen);
        // Enable "alternate scroll" so terminals may translate wheel to arrows
        let _ = execute!(self.terminal.backend_mut(), EnableAlternateScroll);
        if let Ok(size) = self.terminal.size() {
            self.alt_saved_viewport = Some(self.terminal.viewport_area);
            self.terminal.set_viewport_area(ratatui::layout::Rect::new(
                0,
                0,
                size.width,
                size.height,
            ));
            let _ = self.terminal.clear();
        }
        self.alt_screen_active.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Leave alternate screen and restore the previously saved inline viewport, if any.
    ///
    /// Only the request matching the outermost `enter_alt_screen` leaves; an inner one (an
    /// overlay closing over the full-screen view) keeps the alternate screen.
    pub fn leave_alt_screen(&mut self) -> Result<()> {
        if !self.alt_screen_nesting.leave() {
            return Ok(());
        }
        self.switch_to_normal_screen();
        Ok(())
    }

    /// Leave the alternate screen however many requests hold it, as on exit.
    /// Returns true when the terminal was on the alternate screen.
    pub(crate) fn leave_alt_screen_entirely(&mut self) -> bool {
        if !self.alt_screen_nesting.leave_all() {
            return false;
        }
        self.switch_to_normal_screen();
        true
    }

    fn switch_to_normal_screen(&mut self) {
        // Disable alternate scroll when leaving alt-screen
        let _ = execute!(self.terminal.backend_mut(), DisableAlternateScroll);
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        if let Some(saved) = self.alt_saved_viewport.take() {
            self.terminal.set_viewport_area(saved);
        }
        self.alt_screen_active.store(false, Ordering::Relaxed);
    }

    /// Stop reading before the shell's screen becomes visible.
    pub(crate) fn release_input(&self) {
        self.input.release();
    }

    pub(crate) fn restore(&self) -> Result<()> {
        self.release_input();
        restore()
    }

    /// Hand the terminal to a child program such as `$EDITOR` and take it
    /// back once `run` returns. Full-screen programs leave the alternate
    /// screen when they exit, so if the TUI was on it, switch back and
    /// redraw from scratch.
    pub(crate) fn run_external_program<T>(&mut self, run: impl FnOnce() -> T) -> T {
        let _ = self.restore();
        let result = run();
        if set_modes().is_ok() {
            self.input.request_palette();
        }
        if self.alt_screen_active.load(Ordering::Relaxed) {
            let _ = execute!(
                self.terminal.backend_mut(),
                EnterAlternateScreen,
                EnableAlternateScroll
            );
            if let Ok(size) = self.terminal.size() {
                self.terminal.set_viewport_area(ratatui::layout::Rect::new(
                    0,
                    0,
                    size.width,
                    size.height,
                ));
            }
            let _ = self.terminal.clear();
        }
        self.frame_requester().schedule_frame();
        result
    }

    pub fn insert_history_lines(&mut self, lines: Vec<Line<'static>>) {
        self.pending_history_lines.extend(lines);
        self.frame_requester().schedule_frame();
    }

    /// Drop history not yet printed and forget the history on screen, before
    /// the screen is cleared for a reprint.
    pub(crate) fn clear_pending_history_lines(&mut self) {
        self.pending_history_lines.clear();
        self.covered_history.reset();
    }

    pub(crate) fn is_alt_screen_active(&self) -> bool {
        self.alt_screen_active.load(Ordering::Relaxed)
    }

    pub fn draw(
        &mut self,
        height: u16,
        draw_fn: impl FnOnce(&mut custom_terminal::Frame),
    ) -> Result<()> {
        // If we are resuming from ^Z, we need to prepare the resume action now so we can apply it
        // in the synchronized update.
        #[cfg(unix)]
        let mut prepared_resume = self
            .suspend_context
            .prepare_resume_action(&mut self.terminal, &mut self.alt_saved_viewport);

        // Precompute any viewport updates that need a cursor-position query before entering
        // the synchronized update, to avoid racing with the event reader.
        let mut pending_viewport_area: Option<ratatui::layout::Rect> = None;
        {
            let terminal = &mut self.terminal;
            let screen_size = terminal.size()?;
            let last_known_screen_size = terminal.last_known_screen_size;
            // The alternate screen has no inline viewport to keep anchored to the cursor.
            if screen_size != last_known_screen_size
                && !self.alt_screen_active.load(Ordering::Relaxed)
                && let Ok(cursor_pos) = terminal.get_cursor_position()
            {
                let last_known_cursor_pos = terminal.last_known_cursor_pos;
                // If we resized AND the cursor moved, we adjust the viewport area to keep the
                // cursor in the same position. This is a heuristic that seems to work well
                // at least in iTerm2.
                if cursor_pos.y != last_known_cursor_pos.y {
                    let cursor_delta = cursor_pos.y as i32 - last_known_cursor_pos.y as i32;
                    let new_viewport_area = terminal.viewport_area.offset(Offset {
                        x: 0,
                        y: cursor_delta,
                    });
                    pending_viewport_area = Some(new_viewport_area);
                }
            }
        }

        stdout().sync_update(|_| {
            #[cfg(unix)]
            if let Some(prepared) = prepared_resume.take() {
                prepared.apply(&mut self.terminal)?;
            }
            let terminal = &mut self.terminal;
            if let Some(new_area) = pending_viewport_area.take() {
                terminal.set_viewport_area(new_area);
                terminal.clear()?;
            }

            let size = terminal.size()?;
            let inline = !self.alt_screen_active.load(Ordering::Relaxed);
            if inline {
                let uncovered = self
                    .covered_history
                    .take_if_moved(terminal.viewport_area.top(), size.width);
                if !uncovered.is_empty() {
                    self.pending_history_lines.splice(0..0, uncovered);
                }
            }
            // Cap pending lines to avoid unbounded growth if insertion
            // is blocked for an extended period (e.g., full-screen widget).
            const MAX_PENDING_LINES: usize = crate::transcript_reflow::MAX_REFLOW_ROWS;
            if self.pending_history_lines.len() > MAX_PENDING_LINES {
                let excess = self.pending_history_lines.len() - MAX_PENDING_LINES;
                self.pending_history_lines.drain(..excess);
            }

            let mut area = terminal.viewport_area;
            area.height = height.min(size.height);
            area.width = size.width;
            let covered = if inline {
                self.covered_history.covered()
            } else {
                0
            };
            // Where the viewport top would be if it covered no history.
            let anchor = area.y + covered;
            // Covered rows to redraw once the viewport has moved: (from, to).
            let mut redraw: Option<(u16, u16)> = None;
            let stretch_top = size.height.saturating_sub(area.height);
            // New history in this frame is shown above a growing viewport
            // as before, not hidden under it.
            if inline
                && anchor + area.height > size.height
                && (covered > 0 || self.pending_history_lines.is_empty())
            {
                // Taller than the rows below the anchor. Rows above the
                // recorded history (blank, or output from before Nori)
                // scroll away first; the newest history is drawn over
                // rather than scrolled into the scrollback.
                let need = anchor - stretch_top;
                let unrecorded = anchor - self.covered_history.rows_above(anchor);
                let scroll = if covered == 0 {
                    need.min(unrecorded)
                } else {
                    0
                };
                if scroll > 0 {
                    terminal
                        .backend_mut()
                        .scroll_region_up(0..area.top(), scroll)?;
                }
                if stretch_top > area.y {
                    redraw = Some((area.y, stretch_top));
                }
                area.y = stretch_top;
                self.covered_history.set_covered(need - scroll);
            } else if inline && covered > 0 {
                redraw = Some((area.y, anchor));
                area.y = anchor;
                self.covered_history.set_covered(0);
            } else if area.bottom() > size.height {
                // If the viewport has expanded, scroll everything else up to make room.
                self.covered_history.set_covered(0);
                terminal
                    .backend_mut()
                    .scroll_region_up(0..area.top(), area.bottom() - size.height)?;
                area.y = size.height - area.height;
            } else if area.y == 0 && area.height < size.height {
                // Viewport was full-screen (y=0) and has shrunk. Reposition
                // to bottom so insert_history_lines has room above.
                let new_y = size.height - area.height;
                area.y = new_y;

                // Set viewport area and clear BEFORE writing history into
                // the vacated rows. clear() erases from viewport_area.y
                // downward, so we must reposition first to avoid wiping
                // content we're about to paint above the viewport.
                terminal.set_viewport_area(area);
                terminal.clear()?;
                if inline {
                    self.covered_history.reset();
                }

                // Write pending history lines directly into the vacated rows
                // to avoid pushing stale viewport content into scrollback.
                if !self.pending_history_lines.is_empty() {
                    let pending = self.pending_history_lines.clone();
                    crate::insert_history::write_pending_lines_directly(
                        terminal,
                        &mut self.pending_history_lines,
                        new_y,
                    )?;
                    let written = pending.len() - self.pending_history_lines.len();
                    if inline {
                        self.covered_history
                            .record(&pending[..written], size.height);
                    }
                } else {
                    // No pending lines — just clear the stale rows.
                    let writer = terminal.backend_mut();
                    for row in 0..new_y {
                        crossterm::queue!(
                            writer,
                            crossterm::cursor::MoveTo(0, row),
                            crossterm::terminal::Clear(
                                crossterm::terminal::ClearType::UntilNewLine
                            )
                        )?;
                    }
                }
            }
            if area != terminal.viewport_area {
                // Erase from whichever top is higher, so neither old viewport
                // rows nor history the viewport now covers show through.
                let mut clear_from = area;
                clear_from.y = area.y.min(terminal.viewport_area.y);
                terminal.set_viewport_area(clear_from);
                terminal.clear()?;
                terminal.set_viewport_area(area);
            }
            if let Some((from, to)) = redraw {
                // Only lines that end above the viewport; a line it still
                // partly covers is redrawn when it is uncovered.
                let lines: Vec<PlacedLine> = self
                    .covered_history
                    .lines_overlapping(anchor, from, to)
                    .into_iter()
                    .filter(|placed| placed.top.saturating_add(placed.rows) <= to)
                    .collect();
                crate::insert_history::redraw_lines_at(terminal, &lines, from, to)?;
            }

            // While rows are covered, history waits: it belongs after them.
            let held = inline && self.covered_history.covered() > 0;
            if !held
                && !self.pending_history_lines.is_empty()
                && crate::insert_history::insert_history_lines(
                    terminal,
                    self.pending_history_lines.clone(),
                )?
            {
                if inline {
                    self.covered_history
                        .record(&self.pending_history_lines, size.height);
                }
                self.pending_history_lines.clear();
            }
            if inline {
                self.covered_history
                    .note_viewport_top(terminal.viewport_area.top());
            }

            // Update the y position for suspending so Ctrl-Z can place the cursor correctly.
            #[cfg(unix)]
            {
                let inline_area_bottom = if self.alt_screen_active.load(Ordering::Relaxed) {
                    self.alt_saved_viewport
                        .map(|r| r.bottom().saturating_sub(1))
                        .unwrap_or_else(|| area.bottom().saturating_sub(1))
                } else {
                    area.bottom().saturating_sub(1)
                };
                self.suspend_context.set_cursor_y(inline_area_bottom);
            }

            terminal.draw(|frame| {
                draw_fn(frame);
            })
        })?
    }
}

/// Command that emits an OSC 9 desktop notification with a message.
#[derive(Debug, Clone)]
pub struct PostNotification(pub String);

impl Command for PostNotification {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        write!(f, "\x1b]9;{}\x07", self.0)
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> Result<()> {
        Err(std::io::Error::other(
            "tried to execute PostNotification using WinAPI; use ANSI instead",
        ))
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        true
    }
}
