use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use agency_manager_core::Kind;
use agency_manager_core::ops::{self, Context};
use agency_manager_core::paths::Paths;
use agency_manager_core::registry::Entry;

use agency_manager_tui::app::{App, Mode};
use agency_manager_tui::ui;

fn context(name: &str) -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::resolve(
        Some(dir.path().join(format!("{name}-root"))),
        Some(dir.path().join(format!("{name}-dest"))),
        Some(dir.path().join(format!("{name}-agents"))),
        Some(dir.path().join(format!("{name}-plugins"))),
        Some(dir.path().join(format!("{name}-cache"))),
        Some(dir.path().join(format!("{name}-state"))),
    )
    .expect("paths");
    (dir, Context::new(paths, true))
}

fn online_context(name: &str) -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::resolve(
        Some(dir.path().join(format!("{name}-root"))),
        Some(dir.path().join(format!("{name}-dest"))),
        Some(dir.path().join(format!("{name}-agents"))),
        Some(dir.path().join(format!("{name}-plugins"))),
        Some(dir.path().join(format!("{name}-cache"))),
        Some(dir.path().join(format!("{name}-state"))),
    )
    .expect("paths");
    (dir, Context::new(paths, false))
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(c));
    }
}

fn wait_idle(app: &mut App) {
    let started = Instant::now();
    loop {
        app.tick();
        if !app.busy {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "background worker did not finish"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Create a local git repository with two skills and return its file URL.
fn upstream_repo(dir: &Path) -> String {
    let repo = dir.join("upstream");
    for skill in ["hello", "goodbye"] {
        let path = repo.join("skills").join(skill);
        std::fs::create_dir_all(&path).expect("skill dir");
        std::fs::write(
            path.join("SKILL.md"),
            format!("---\nname: {skill}\ndescription: A demo skill.\n---\n"),
        )
        .expect("skill");
    }
    let commands: &[&[&str]] = &[
        &["init", "-q", "-b", "main"],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["add", "."],
        &["commit", "-qm", "initial"],
    ];
    for args in commands {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(*args)
            .status()
            .expect("git");
        assert!(status.success(), "git {args:?}");
    }
    format!("file://{}", repo.display())
}

fn seed_vendored(ctx: &Context, repo: &str, assets: &[(Kind, &str)]) {
    let mut registry = ctx.load().expect("registry");
    for (kind, id) in assets {
        let path = ctx.paths.asset_path(*kind, "vendored", id);
        match kind {
            Kind::Skill => {
                std::fs::create_dir_all(&path).expect("skill dir");
                std::fs::write(
                    path.join("SKILL.md"),
                    format!("---\nname: {id}\ndescription: Seeded.\n---\n"),
                )
                .expect("skill");
            }
            Kind::Agent => {
                std::fs::write(&path, "---\ndescription: Seeded.\n---\n").expect("agent");
            }
            Kind::Plugin => {
                std::fs::create_dir_all(&path).expect("plugin dir");
                std::fs::write(path.join("package.json"), "{\"name\":\"seeded\"}\n")
                    .expect("plugin");
            }
        }
        registry
            .insert(Entry::vendored(
                *kind,
                *id,
                "vendored",
                repo,
                *id,
                "main",
                "0123456789abcdef",
            ))
            .expect("insert");
    }
    registry.save().expect("save");
    ops::install_assets(ctx, &registry, &[], &[], false, false).expect("install");
}

#[test]
fn init_screen_is_rendered_without_a_registry() {
    let (_dir, ctx) = context("init");
    let mut app = App::new(ctx);
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("No managed asset directory yet"));
    assert!(text.contains("initialize"));
    assert!(text.contains("agency-manager skill"));
}

#[test]
fn initializing_asks_whether_to_install_the_agency_manager_skill() {
    let (_dir, ctx) = context("init-prompt");
    let mut app = App::new(ctx);

    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));

    assert_eq!(app.mode, Mode::Confirm);
    let prompt = &app.confirm.as_ref().expect("confirmation").prompt;
    assert!(prompt.contains("agency-manager skill"));
    assert!(prompt.contains(ops::SELF_SKILL_NAME));
}

#[test]
fn a_declined_wizard_question_is_not_asked_again() {
    let (_dir, ctx) = context("wizard-declined");
    ops::init(&ctx, true).expect("init");

    let mut app = App::new(ctx.clone());
    assert_eq!(app.mode, Mode::Confirm);
    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    assert_eq!(app.mode, Mode::Normal);

    let app = App::new(ctx);
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.confirm.is_none());
}

#[test]
fn the_wizard_skips_an_already_registered_skill() {
    let (_dir, ctx) = context("wizard-present");
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Skill,
        ops::SELF_SKILL_NAME,
        "Mine.",
        false,
    )
    .expect("new");

    let app = App::new(ctx);
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.confirm.is_none());
}

#[test]
fn dashboard_renders_every_kind_and_shortcuts() {
    let (_dir, ctx) = context("dashboard");
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "my-skill", "Mine.", false).expect("skill");
    ops::new_asset(&ctx, &mut registry, Kind::Agent, "my-agent", "Mine.", false).expect("agent");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Plugin,
        "my-plugin",
        "Mine.",
        false,
    )
    .expect("plugin");

    let mut app = App::new(ctx);
    if app.mode == Mode::Confirm {
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    }
    let mut terminal = Terminal::new(TestBackend::new(120, 36)).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("my-skill"));
    assert!(text.contains("my-agent"));
    assert!(text.contains("my-plugin"));
    assert!(text.contains("KIND"));
    assert!(text.contains("skill"));
    assert!(text.contains("agent"));
    assert!(text.contains("plugin"));
    assert!(text.contains("kind"));
    assert!(text.contains("upstreams"));
}

#[test]
fn a_faulty_repository_is_visible_and_marked() {
    let (dir, ctx) = context("faulty");
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    let missing = format!("file://{}", dir.path().join("missing").display());
    let entry = ops::declare_repo(
        &ctx,
        &ops::AddOptions {
            repo: missing,
            path: ".".to_string(),
            kinds: Vec::new(),
            as_id: None,
            branch: None,
            rev: None,
            no_fetch: true,
            no_install: true,
        },
        &mut registry,
    )
    .expect("declare");
    ops::resolve_repo(
        &ctx,
        &mut registry,
        &entry.id,
        &Kind::ALL,
        None,
        false,
        true,
    );

    let mut app = App::new(ctx);
    let mut terminal = Terminal::new(TestBackend::new(120, 36)).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("faulty"));
    assert!(text.contains("missing"));
}

#[test]
fn installing_one_unlinked_asset_keeps_every_other_link() {
    let (_dir, ctx) = context("install-one");
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("alpha");
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "beta", "Beta.", false).expect("beta");
    ops::uninstall_assets(
        &ctx,
        &registry,
        &["alpha".to_string()],
        &[Kind::Skill],
        false,
        false,
    )
    .expect("uninstall");
    assert!(!ctx.paths.dest().join("alpha").exists());

    let mut app = App::new(ctx.clone());
    // Decline the wizard offer so keys reach the dashboard.
    if app.mode == Mode::Confirm {
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    }
    assert_eq!(app.mode, Mode::Normal);
    assert_eq!(
        app.selected_status().map(|status| status.id.as_str()),
        Some("alpha")
    );

    app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));

    assert!(ctx.paths.dest().join("alpha").is_symlink());
    assert!(ctx.paths.dest().join("beta").is_symlink());
}

#[test]
fn adding_from_the_tui_vendors_without_linking_unless_the_toggle_is_on() {
    let (dir, ctx) = online_context("tui-add");
    let url = upstream_repo(dir.path());
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Skill,
        ops::SELF_SKILL_NAME,
        "Mine.",
        false,
    )
    .expect("self");

    let mut app = App::new(ctx.clone());
    assert_eq!(app.mode, Mode::Normal);

    // The add form starts with the link toggle off.
    press(&mut app, KeyCode::Char('a'));
    assert_eq!(app.mode, Mode::Form);
    let link = app
        .form
        .as_ref()
        .expect("form")
        .fields
        .iter()
        .find(|field| field.label == "link")
        .expect("link field");
    assert!(!link.is_on(), "default is vendor only");

    type_text(&mut app, &url);
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "skills/goodbye");
    press(&mut app, KeyCode::Enter);
    wait_idle(&mut app);

    assert!(
        ctx.paths
            .asset_path(Kind::Skill, "vendored", "goodbye")
            .join("SKILL.md")
            .is_file()
    );
    assert!(
        !ctx.paths.dest().join("goodbye").exists(),
        "the default add does not link"
    );

    // Turn the toggle on for the second skill.
    press(&mut app, KeyCode::Char('a'));
    type_text(&mut app, &url);
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "skills/hello");
    for _ in 0..5 {
        press(&mut app, KeyCode::Tab);
    }
    assert_eq!(
        app.form.as_ref().expect("form").fields[6].label,
        "link",
        "the toggle is the active field"
    );
    press(&mut app, KeyCode::Char(' '));
    assert!(app.form.as_ref().expect("form").fields[6].is_on());
    press(&mut app, KeyCode::Enter);
    wait_idle(&mut app);

    assert!(
        ctx.paths.dest().join("hello").is_symlink(),
        "the toggle links the new skill"
    );
    assert!(!ctx.paths.dest().join("goodbye").exists());
}

#[test]
fn the_new_form_creates_an_agent() {
    let (_dir, ctx) = context("tui-new-agent");
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Skill,
        ops::SELF_SKILL_NAME,
        "Mine.",
        false,
    )
    .expect("self");

    let mut app = App::new(ctx.clone());
    press(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "agent");
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "my-agent");
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "Think.");
    press(&mut app, KeyCode::Enter);

    let path = ctx.paths.asset_path(Kind::Agent, "authored", "my-agent");
    assert!(path.is_file());
    assert!(
        std::fs::read_to_string(&path)
            .expect("agent")
            .contains("mode: subagent")
    );
    assert!(
        ctx.paths
            .dest_for(Kind::Agent)
            .join("my-agent.md")
            .is_symlink()
    );
}

#[test]
fn the_upstream_overview_lists_repositories_and_unlinks_one_as_a_group() {
    let (_dir, ctx) = context("tui-upstreams");
    ops::init(&ctx, true).expect("init");
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Skill,
        ops::SELF_SKILL_NAME,
        "Mine.",
        false,
    )
    .expect("self");
    seed_vendored(
        &ctx,
        "git@github.com:sshine/skills.git",
        &[
            (Kind::Skill, "alpha"),
            (Kind::Skill, "beta"),
            (Kind::Agent, "gamma"),
        ],
    );

    let mut app = App::new(ctx.clone());
    assert_eq!(app.mode, Mode::Normal);
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");

    // The shortcut is visible in the keybar.
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("upstreams"));

    // The help screen documents it too.
    press(&mut app, KeyCode::Char('?'));
    assert_eq!(app.mode, Mode::Help);
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("upstream overview"));
    press(&mut app, KeyCode::Char('x'));
    assert_eq!(app.mode, Mode::Normal);

    press(&mut app, KeyCode::Char('v'));
    assert_eq!(app.mode, Mode::Upstreams);
    assert_eq!(app.upstreams.len(), 1);
    assert_eq!(app.upstreams[0].repo, "git@github.com:sshine/skills.git");

    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("git@github.com:sshine/skills.git"));
    assert!(text.contains("ASSETS"));
    assert!(text.contains("LINKED"));

    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Confirm);
    let prompt = &app.confirm.as_ref().expect("confirmation").prompt;
    assert!(prompt.contains("Unlink 3 asset(s)"));

    press(&mut app, KeyCode::Char('y'));
    wait_idle(&mut app);
    assert_eq!(
        app.mode,
        Mode::Upstreams,
        "unlinking returns to the overview"
    );
    assert!(!ctx.paths.dest().join("alpha").exists());
    assert!(!ctx.paths.dest().join("beta").exists());
    assert!(!ctx.paths.dest_for(Kind::Agent).join("gamma.md").exists());
    assert!(
        ctx.paths
            .asset_path(Kind::Skill, "vendored", "alpha")
            .join("SKILL.md")
            .is_file(),
        "unlinking keeps the vendored files"
    );
    assert!(
        ctx.load()
            .expect("registry")
            .get(Kind::Skill, "alpha")
            .is_some(),
        "unlinking keeps the registry entries"
    );
}

fn buffer_text(buffer: &ratatui::buffer::Buffer) -> String {
    let area = buffer.area();
    let mut text = String::new();
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(cell) = buffer.cell((x, y)) {
                text.push_str(cell.symbol());
            }
        }
        text.push('\n');
    }
    text
}
