//! The window's callable set. Local editor actions never enter this registry.

use crate::{Command, Context, Help, Output, OutputClosed, Rating, Registry, Status, Where};

pub const DEFAULT_MARK: &str = "(default)";
type Result = std::result::Result<Status, OutputClosed>;
type Action = fn(&mut dyn Context, &[String], &mut dyn Output) -> Result;

struct Builtin(Help, Action);

impl Command for Builtin {
    fn name(&self) -> &'static [&'static str] {
        self.0.name
    }
    fn help(&self) -> &'static str {
        self.0.help
    }
    fn usage(&self) -> &'static str {
        self.0.usage
    }
    fn rating(&self) -> Rating {
        self.0.rating
    }
    fn runs_on(&self) -> Where {
        Where::UiThread
    }
    fn run(&self, ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Status {
        (self.1)(ctx, args, out).unwrap_or(Status::Failed)
    }
}

pub fn builtins() -> Registry {
    use Rating::{Act, Query};
    let mut registry = Registry::default();
    let mut add = |name: &'static [&'static str], help, usage, rating, action: Action| {
        registry
            .register(Builtin(
                Help {
                    name,
                    help,
                    usage,
                    rating,
                },
                action,
            ))
            .expect("unique built-in command");
    };
    add(
        &["backend"],
        "the renderer drawing this shell, and its adapter",
        "backend",
        Query,
        backend,
    );
    add(
        &["help"],
        "lists these commands or explains one",
        "help [command]",
        Query,
        help,
    );
    add(
        &["mystify"],
        "the animation behind the text: on, off, or switched",
        "mystify [on|off]",
        Act,
        mystify,
    );
    add(
        &["overlay"],
        "shows or hides the text (also Ctrl+Shift+`)",
        "overlay [on|off|toggle]",
        Act,
        overlay,
    );
    add(
        &["scheme", "list"],
        "lists the available schemes",
        "scheme list",
        Query,
        scheme_list,
    );
    add(
        &["scheme", "set"],
        "draws a scheme for this session",
        "scheme set NAME",
        Act,
        scheme_set,
    );
    add(
        &["title"],
        "sets the title until the program changes it",
        "title TEXT",
        Act,
        title,
    );
    add(&["version"], "Xiu's version", "version", Query, version);
    // Append new commands to preserve the IDs in existing audit records.
    add(
        &["scene"],
        "Return the console to its flat position.",
        "scene reset",
        Act,
        scene,
    );
    registry
}

/// Local shorthand for the editor. The wire requires an explicit list or set path.
pub fn current_scheme() -> impl Command {
    Builtin(
        Help {
            name: &["scheme"],
            help: "the scheme behind the text: list, set NAME, or the one drawn",
            usage: "scheme [list|set NAME]",
            rating: Rating::Query,
        },
        scheme_current,
    )
}

pub fn format_help(entry: &Help) -> String {
    format!("{:<11} {}", entry.name.join(" "), entry.help)
}

fn line(out: &mut dyn Output, text: &str) -> Result {
    out.stdout(format!("{text}\n").as_bytes())?;
    Ok(Status::Done)
}

fn error(out: &mut dyn Output, status: Status, text: &str) -> Result {
    out.stderr(format!("{text}\n").as_bytes())?;
    Ok(status)
}

fn help(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    let entries = ctx.command_help();
    if args.is_empty() {
        for entry in &entries {
            line(out, &format_help(entry))?;
        }
        return Ok(Status::Done);
    }
    let wanted = args.join(" ");
    if let Some(entry) = entries.iter().find(|e| e.name.join(" ") == wanted) {
        return line(out, &format!("{}  {}", entry.usage, entry.help));
    }
    error(
        out,
        Status::Usage,
        &format!("help: no such command: {wanted}"),
    )
}

fn backend(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    if !args.is_empty() {
        return error(out, Status::Usage, "usage: backend");
    }
    line(out, &ctx.backend_text())
}

fn version(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    if !args.is_empty() {
        return error(out, Status::Usage, "usage: version");
    }
    line(out, &format!("Liminal 修 {}", ctx.version()))
}

fn title(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    let text = args.join(" ");
    if text.trim().is_empty() || text.len() > 1024 || text.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return error(out, Status::Usage, "usage: title TEXT");
    }
    ctx.set_title(&text);
    Ok(Status::Done)
}

fn scene(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    match ctx.reset_scene(args) {
        Ok(()) => Ok(Status::Done),
        Err(usage) => error(out, Status::Usage, usage),
    }
}

fn mystify(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    let on = match args {
        [] => !ctx.mystify(),
        [arg] if arg == "on" => true,
        [arg] if arg == "off" => false,
        _ => {
            return error(
                out,
                Status::Usage,
                "mystify: say on, off, or nothing to switch it",
            );
        }
    };
    ctx.set_mystify(on);
    line(out, if on { "mystify: on" } else { "mystify: off" })
}

fn overlay(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    let on = match args {
        [] => !ctx.overlay(),
        [arg] if arg == "toggle" => !ctx.overlay(),
        [arg] if arg == "on" => true,
        [arg] if arg == "off" => false,
        _ => {
            return error(
                out,
                Status::Usage,
                "overlay: say on, off, toggle, or nothing to switch it (or click the circle, or Ctrl+Shift+`)",
            );
        }
    };
    ctx.set_overlay(on);
    line(out, if on { "overlay: on" } else { "overlay: off" })
}

const SCHEME_USAGE: &str = "scheme: say list, set NAME, or nothing to see the one drawn";

fn scheme_list(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    if !args.is_empty() {
        return error(out, Status::Usage, SCHEME_USAGE);
    }
    if ctx.schemes().is_empty() {
        return line(out, "no schemes: nothing is drawn behind the text");
    }
    let labels: Vec<String> = ctx
        .schemes()
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            if i == 0 {
                format!("{name} {DEFAULT_MARK}")
            } else {
                name.clone()
            }
        })
        .collect();
    let width = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    for ((name, what), label) in ctx.schemes().iter().zip(labels) {
        let mark = if ctx.active_scheme() == Some(name.as_str()) {
            '*'
        } else {
            ' '
        };
        line(out, &format!("{mark} {label:<width$}  {what}"))?;
    }
    Ok(Status::Done)
}

fn scheme_set(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    let name = match args {
        [] => {
            return error(
                out,
                Status::Usage,
                "scheme set: say which (scheme list lists them)",
            );
        }
        [name] => name,
        _ => return error(out, Status::Usage, SCHEME_USAGE),
    };
    if !ctx.set_scheme(name) {
        return error(
            out,
            Status::Failed,
            &format!("scheme: no scheme called {name} (scheme list lists them)"),
        );
    }
    scheme_current(ctx, &[], out)
}

fn scheme_current(ctx: &mut dyn Context, args: &[String], out: &mut dyn Output) -> Result {
    if !args.is_empty() {
        return error(out, Status::Usage, SCHEME_USAGE);
    }
    let off = if ctx.mystify() {
        ""
    } else {
        " (the animation is off: mystify on shows it)"
    };
    match ctx.active_scheme() {
        Some(name) => line(out, &format!("scheme: {name}{off}")),
        None => line(out, "scheme: none (this Xiu has no schemes)"),
    }
}
