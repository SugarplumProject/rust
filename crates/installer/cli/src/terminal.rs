//! How the commands look: with colours, bars and prompts on a terminal, and as plain lines elsewhere.

use std::fmt::Display;
use std::io::{self, IsTerminal};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use anstream::{eprintln, println};
use indicatif::{ProgressBar, ProgressStyle};
use inquire::{Confirm, Password, PasswordDisplayMode, Text};
use owo_colors::OwoColorize;
use sugarplum_installer_setup::{End, Face, Problem, Tone};
use zeroize::Zeroizing;

/// Lines are not longer than this, or than the terminal is wide.
const WIDTH: usize = 80;

/// How many percent are between two plain lines.
const STEP: u64 = 10;

const SPINNER: &str = "{spinner} {msg} ({elapsed})";
const BAR: &str = "{spinner} {msg}\n  {bar:40} {percent:>3} %";
const BAR_WITH_ESTIMATE: &str = "{spinner} {msg}\n  {bar:40} {percent:>3} %, {eta} left";

/// The user's side of a command.
pub(crate) struct Terminal {
    /// Whether there is somebody to ask.
    can_ask: bool,
    /// Whether what it prints is for a terminal, not for a file or another program.
    is_pretty: bool,
    task: Mutex<Option<Task>>,
}

/// What takes a while.
struct Task {
    what: String,
    bar: Option<ProgressBar>,
    has_estimate: bool,
    /// The next percentage for which there is a plain line.
    next: u64,
}

impl Terminal {
    pub(crate) fn new() -> Self {
        let is_pretty = io::stdout().is_terminal() && io::stderr().is_terminal();
        Self {
            can_ask: is_pretty && io::stdin().is_terminal(),
            is_pretty,
            task: Mutex::new(None),
        }
    }

    fn finish(&self, task: Option<Task>, end: End) {
        let Some(Task {
            what,
            bar: Some(bar),
            ..
        }) = task
        else {
            return;
        };
        bar.finish_and_clear();
        match end {
            End::Done => println!("{} {what}", "✓".green()),
            End::Failed => println!("{} {what}", "✗".red()),
            End::Left => {}
        }
    }

    /// Prints a text after a mark, with its other lines below its first.
    fn print(&self, mark: impl Display, text: &str) {
        if self.is_pretty {
            let lines = wrap(text, width() - 2);
            println!("{mark} {}", lines.join("\n  "));
        } else {
            println!("{mark} {text}");
        }
    }
}

impl Face for Terminal {
    fn say(&self, tone: Tone, text: &str) {
        match (tone, self.is_pretty) {
            (Tone::Title, true) => println!("\n{}", text.bold()),
            (Tone::Plain, true) => println!("{}", wrap(text, width()).join("\n")),
            (Tone::Title | Tone::Plain, false) => println!("{text}"),
            (Tone::Item, true) => self.print("•".dimmed(), text),
            (Tone::Item, false) => self.print("-", text),
            (Tone::Good, true) => self.print("✓".green(), text),
            (Tone::Good, false) => self.print("OK:", text),
            (Tone::Warning, true) => self.print("!".yellow(), text),
            (Tone::Warning, false) => self.print("Warning:", text),
            (Tone::Unchecked, true) => self.print("?".cyan(), text),
            (Tone::Unchecked, false) => self.print("Not checked:", text),
        }
    }

    fn problem(&self, problem: &Problem) {
        let Problem { what, next, detail } = problem;
        if !self.is_pretty {
            eprintln!("Problem: {what}");
            if !next.is_empty() {
                eprintln!("  {next}");
            }
            if let Some(detail) = detail {
                eprintln!("  Details: {detail}");
            }
            return;
        }
        // All in one place, so that a problem in a list stays in its place.
        self.print("✗".red(), &what.bold().to_string());
        let indented = |text: &str| wrap(text, width() - 2).join("\n  ");
        if !next.is_empty() {
            println!("  {}", indented(next));
        }
        if let Some(detail) = detail {
            println!("  {}", indented(&format!("Details: {detail}")).dimmed());
        }
    }

    fn can_ask(&self) -> bool {
        self.can_ask
    }

    fn ask_installer(&self) -> Option<String> {
        Text::new("Where is it?")
            .with_help_message("You can type the path or drop the file here")
            .prompt()
            .ok()
    }

    fn ask_key(&self) -> Option<Zeroizing<String>> {
        Password::new("Your key:")
            .with_display_mode(PasswordDisplayMode::Masked)
            .without_confirmation()
            .prompt()
            .ok()
            .map(Zeroizing::new)
    }

    fn confirm(&self, question: &str) -> Option<bool> {
        Confirm::new(question).with_default(false).prompt().ok()
    }

    fn begin(&self, what: &str) {
        // Before there is another bar, as two would draw over each other.
        self.end(End::Done);
        let bar = self.is_pretty.then(|| {
            let bar = ProgressBar::new_spinner().with_message(what.to_owned());
            bar.set_style(style(SPINNER));
            bar.enable_steady_tick(Duration::from_millis(120));
            bar
        });
        if bar.is_none() {
            println!("{what}");
        }
        let task = Task {
            what: what.to_owned(),
            bar,
            has_estimate: false,
            next: STEP,
        };
        *self.task.lock().unwrap_or_else(PoisonError::into_inner) = Some(task);
    }

    fn progress(&self, done: u64, total: u64) {
        let mut task = self.task.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(task) = task.as_mut() else { return };
        if let Some(bar) = &task.bar {
            if bar.length() != Some(total) {
                bar.set_length(total);
                bar.set_style(style(BAR));
            }
            // The first guesses are years.
            if !task.has_estimate && done >= total / 50 {
                task.has_estimate = true;
                bar.set_style(style(BAR_WITH_ESTIMATE));
            }
            bar.set_position(done);
            return;
        }
        let percent = (done * 100).checked_div(total).unwrap_or(100);
        if percent >= task.next {
            let step = percent - percent % STEP;
            println!("  {step} %");
            task.next = step + STEP;
        }
    }

    fn end(&self, end: End) {
        let task = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.finish(task, end);
    }
}

/// The templates are all in this file, so a wrong one shows as soon as it is used, and only costs its look.
fn style(template: &str) -> ProgressStyle {
    ProgressStyle::with_template(template).unwrap_or_else(|_| ProgressStyle::default_spinner())
}

fn width() -> usize {
    let size = rustix::termios::tcgetwinsize(io::stdout());
    text_width(size.map_or(WIDTH, |size| usize::from(size.ws_col)))
}

/// A terminal can say that it has no columns, as the one that `apt` gives the scripts of a package does. Then nobody knows how many.
fn text_width(columns: usize) -> usize {
    match columns {
        0 => WIDTH,
        columns => columns.clamp(20, WIDTH),
    }
}

/// Breaks a text between its words.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let Some(line) = lines.last_mut() else { break };
        if line.is_empty() {
            line.push_str(word);
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_broken_between_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(
            wrap("/a/path/that/is/long is", 7),
            ["/a/path/that/is/long", "is"]
        );
        assert_eq!(wrap("", 7), [""]);
    }

    #[test]
    fn a_terminal_without_a_size_is_not_a_narrow_one() {
        assert_eq!([0, 5, 50, 500].map(text_width), [WIDTH, 20, 50, WIDTH]);
    }

    #[test]
    fn the_templates_are_right() {
        for template in [SPINNER, BAR, BAR_WITH_ESTIMATE] {
            ProgressStyle::with_template(template).unwrap();
        }
    }
}
