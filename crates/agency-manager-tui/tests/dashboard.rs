use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use agency_manager_core::Kind;
use agency_manager_core::ops::{self, Context};
use agency_manager_core::paths::Paths;
use agency_manager_core::registry::Entry;

use agency_manager_tui::app::{App, Mode, Tab};
use agency_manager_tui::ui;
use agency_manager_tui::viewer::Viewer;
use promptui_core::widgets::tab_bar::TabBar;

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
    assert!(prompt.contains("skills, agents and OpenCode plugins"));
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
    assert!(text.contains("upstreams"));
    assert!(text.contains("All (0 vendored, 3 authored)"));
    assert!(text.contains("Enter"));
    assert!(text.contains("tabs"));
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

#[test]
fn tabs_show_registered_unregistered_and_repo_counts() {
    let (dir, ctx) = context("tab-counts");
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
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "beta", "Beta.", false).expect("beta");
    ops::new_asset(&ctx, &mut registry, Kind::Agent, "gamma", "Gamma.", false).expect("gamma");
    ops::new_asset(&ctx, &mut registry, Kind::Plugin, "timer", "Timer.", false).expect("timer");
    seed_vendored(
        &ctx,
        "git@github.com:sshine/skills.git",
        &[(Kind::Skill, "alpha")],
    );

    // An asset on disk that the registry does not know about.
    let orphan = ctx.paths.asset_path(Kind::Skill, "authored", "orphan");
    std::fs::create_dir_all(&orphan).expect("orphan dir");
    std::fs::write(orphan.join("SKILL.md"), "---\nname: orphan\n---\n").expect("orphan");

    // A repository declaration is counted separately from vendored assets.
    let mut registry = ctx.load().expect("registry");
    let missing = format!("file://{}", dir.path().join("missing").display());
    ops::declare_repo(
        &ctx,
        &ops::AddOptions {
            repo: missing,
            path: ".".to_string(),
            kinds: vec![Kind::Skill],
            as_id: None,
            branch: None,
            rev: None,
            no_fetch: true,
            no_install: true,
        },
        &mut registry,
    )
    .expect("declare");

    let app = App::new(ctx);
    let labels = app.tab_labels();
    assert_eq!(
        labels,
        vec![
            (
                Tab::All,
                "All (1 vendored, 4 authored, 1 unregistered, 1 repo)".to_string()
            ),
            (
                Tab::Skills,
                "Skills (1 vendored, 2 authored, 1 unregistered, 1 repo)".to_string()
            ),
            (Tab::Plugins, "Plugins (0 vendored, 1 authored)".to_string()),
            (Tab::Agents, "Agents (0 vendored, 1 authored)".to_string()),
        ]
    );
}

#[test]
fn the_active_tab_filters_rows_and_is_visible() {
    let (_dir, ctx) = context("tab-filter");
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
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).expect("terminal");

    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Skills);
    assert!(
        app.visible_indices()
            .iter()
            .all(|index| app.statuses[*index].kind == Kind::Skill)
    );
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("Skills (0 vendored, 2 authored)"));
    assert!(!text.contains("my-agent"));
    assert!(!text.contains("my-plugin"));

    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Plugins);
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("Plugins (0 vendored, 1 authored)"));
    assert!(!text.contains("my-skill"));

    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Agents);
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::All);
}

#[test]
fn the_dashboard_uses_the_terminal_background_and_a_black_selected_row() {
    let (_dir, ctx) = context("background");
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
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("alpha");

    let mut app = App::new(ctx);
    app.notify_error("a notice must not paint a panel");
    let mut terminal = Terminal::new(TestBackend::new(120, 36)).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");

    let buffer = terminal.backend().buffer();
    let tab_rows = tab_bar_rows(&app, buffer.area.width);
    for (index, cell) in buffer.content.iter().enumerate() {
        let y = index as u16 / buffer.area.width;
        assert!(
            tab_rows.contains(&y)
                || cell.bg == ratatui::style::Color::Reset
                || cell.bg == ratatui::style::Color::Black,
            "cell {index} has a panel background: {:?}",
            cell.bg
        );
    }
    assert_eq!(
        buffer.cell((0, tab_rows.start + 1)).expect("active bar").fg,
        app.theme.secondary
    );

    let selected_y = (0..buffer.area.height)
        .find(|y| row_text(buffer, *y).contains('›'))
        .expect("selected row");
    for x in 0..buffer.area.width {
        let cell = buffer.cell((x, selected_y)).expect("cell");
        assert_eq!(
            cell.bg,
            ratatui::style::Color::Black,
            "selected row column {x} is not black"
        );
    }

    // The filter field is a promptui TextField, which paints its own
    // background; the dashboard restores the terminal background over it.
    press(&mut app, KeyCode::Char('/'));
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let filter_buffer = terminal.backend().buffer();
    let filter_tab_rows = tab_bar_rows(&app, filter_buffer.area.width);
    for (index, cell) in filter_buffer.content.iter().enumerate() {
        let y = index as u16 / filter_buffer.area.width;
        assert!(
            filter_tab_rows.contains(&y)
                || cell.bg == ratatui::style::Color::Reset
                || cell.bg == ratatui::style::Color::Black,
            "filter cell {index} has a panel background: {:?}",
            cell.bg
        );
    }
}

#[test]
fn a_long_description_is_truncated_but_the_essentials_stay_visible() {
    let (_dir, ctx) = context("detail");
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
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "long", "Long.", false).expect("long");

    let description = format!(
        "{} omega",
        "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu \
         nu xi omicron pi rho sigma tau upsilon phi chi psi "
            .repeat(4)
    );
    let path = ctx.paths.asset_path(Kind::Skill, "authored", "long");
    std::fs::write(
        path.join("SKILL.md"),
        format!("---\ndescription: {description}\nmetadata:\n  version: 9.9.9\n---\n# long\n"),
    )
    .expect("write skill");

    let mut app = App::new(ctx);
    let position = app
        .visible_indices()
        .into_iter()
        .position(|index| app.statuses[index].id == "long")
        .expect("long");
    app.selected = position;

    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains('…'), "the description is ellipsized");
    assert!(text.contains("origin"));
    assert!(text.contains("authored"));
    assert!(text.contains("link"));
    assert!(text.contains("source"));
    assert!(text.contains("version"));
    assert!(text.contains("9.9.9"));
    assert!(!text.contains("omega"), "the description does not overflow");
}

#[test]
fn the_table_keeps_three_assets_visible_below_the_selection() {
    let (_dir, ctx) = context("table-lookahead");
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
    for index in 0..12 {
        ops::new_asset(
            &ctx,
            &mut registry,
            Kind::Skill,
            &format!("asset-{index:02}"),
            "Seeded.",
            false,
        )
        .expect("asset");
    }

    let mut app = App::new(ctx);
    let ids: Vec<String> = app
        .visible_indices()
        .into_iter()
        .filter_map(|index| app.statuses.get(index).map(|status| status.id.clone()))
        .collect();
    assert!(ids.len() >= 8, "the list must be long enough to scroll");

    let mut terminal = Terminal::new(TestBackend::new(120, 24)).expect("terminal");
    for selected in [5, ids.len() - 4] {
        app.selected = selected;
        terminal
            .draw(|frame| ui::draw(frame, &mut app))
            .expect("draw");
        let buffer = terminal.backend().buffer();
        let selected_y = (0..buffer.area.height)
            .find(|y| row_text(buffer, *y).contains('›'))
            .expect("selected row");
        for step in 1..=3usize {
            let below = row_text(buffer, selected_y + step as u16);
            let expected = &ids[selected + step];
            assert!(
                below.contains(expected),
                "{step} rows below the selection should show {expected}: {below:?}"
            );
        }
    }
}

#[test]
fn enter_opens_a_scrollable_viewer_for_the_selected_asset() {
    let (_dir, ctx) = context("viewer-scroll");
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
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "long", "Long.", false).expect("long");

    let path = ctx.paths.asset_path(Kind::Skill, "authored", "long");
    let mut content = String::from("---\nname: long\n---\n");
    for line in 0..200 {
        content.push_str(&format!("line {line:03} of a long skill file\n"));
    }
    content.push_str("THE-END-OF-THE-FILE\n");
    std::fs::write(path.join("SKILL.md"), content).expect("write skill");

    let mut app = App::new(ctx);
    let position = app
        .visible_indices()
        .into_iter()
        .position(|index| app.statuses[index].id == "long")
        .expect("long");
    app.selected = position;

    press(&mut app, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Viewer);
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("viewer · skill/long"));
    assert!(!text.contains("THE-END-OF-THE-FILE"));

    press(&mut app, KeyCode::Char('G'));
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(
        text.contains("THE-END-OF-THE-FILE"),
        "G reaches the end of the file"
    );
    assert!(app.viewer.as_ref().expect("viewer").scroll > 0);
    assert!(
        app.viewer.as_ref().expect("viewer").scroll
            <= app.viewer.as_ref().expect("viewer").max_scroll
    );

    press(&mut app, KeyCode::Char('g'));
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    assert!(!buffer_text(terminal.backend().buffer()).contains("THE-END-OF-THE-FILE"));

    // The viewer keeps the terminal background too, below the tab strip.
    let viewer_buffer = terminal.backend().buffer();
    let tab_rows = tab_bar_rows(&app, viewer_buffer.area.width);
    for (index, cell) in viewer_buffer.content.iter().enumerate() {
        let y = index as u16 / viewer_buffer.area.width;
        assert!(
            tab_rows.contains(&y)
                || cell.bg == ratatui::style::Color::Reset
                || cell.bg == ratatui::style::Color::Black,
            "viewer cell {index} has a panel background: {:?}",
            cell.bg
        );
    }

    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn the_viewer_selects_the_primary_file_for_each_kind() {
    let (_dir, ctx) = context("viewer-files");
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
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("skill");
    ops::new_asset(&ctx, &mut registry, Kind::Agent, "think", "Think.", false).expect("agent");
    ops::new_asset(&ctx, &mut registry, Kind::Plugin, "timer", "Timer.", false).expect("plugin");

    let registry = ctx.load().expect("registry");
    let statuses = ops::list(&ctx, &registry, &[], &[], false, false).expect("list");
    let status = |kind, id: &str| {
        statuses
            .iter()
            .find(|status| status.kind == kind && status.id == id)
            .expect("status")
    };

    let skill = Viewer::open(status(Kind::Skill, "alpha"));
    assert!(
        skill
            .content_path
            .as_deref()
            .is_some_and(|path| path.ends_with("SKILL.md"))
    );

    let agent = Viewer::open(status(Kind::Agent, "think"));
    assert!(
        agent
            .content_path
            .as_deref()
            .is_some_and(|path| path.ends_with("think.md"))
    );

    let plugin_dir = ctx.paths.asset_path(Kind::Plugin, "authored", "timer");
    std::fs::write(plugin_dir.join("README.md"), "# Timer plugin\n").expect("readme");
    let plugin = Viewer::open(status(Kind::Plugin, "timer"));
    assert!(
        plugin
            .content_path
            .as_deref()
            .is_some_and(|path| path.ends_with("README.md"))
    );
    assert_eq!(plugin.content, vec!["# Timer plugin"]);

    std::fs::remove_file(plugin_dir.join("README.md")).expect("remove readme");
    let plugin = Viewer::open(status(Kind::Plugin, "timer"));
    assert!(
        plugin
            .content_path
            .as_deref()
            .is_some_and(|path| path.ends_with("package.json"))
    );
    assert!(plugin.content.join("\n").contains("timer"));
}

#[test]
fn a_repository_declaration_opens_a_message_instead_of_panicking() {
    let (dir, ctx) = context("viewer-repo");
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
    let missing = format!("file://{}", dir.path().join("missing").display());
    ops::declare_repo(
        &ctx,
        &ops::AddOptions {
            repo: missing,
            path: ".".to_string(),
            kinds: vec![Kind::Skill],
            as_id: None,
            branch: None,
            rev: None,
            no_fetch: true,
            no_install: true,
        },
        &mut registry,
    )
    .expect("declare");

    let statuses =
        ops::list(&ctx, &ctx.load().expect("registry"), &[], &[], false, false).expect("list");
    let repo = statuses
        .iter()
        .find(|status| status.is_repo())
        .expect("repo");
    let viewer = Viewer::open(repo);
    assert!(viewer.content.is_empty());
    assert!(
        viewer
            .message
            .as_deref()
            .is_some_and(|message| message.contains("Repository declaration"))
    );
}

/// Rows occupied by the tab bar: the header is row 0, followed by the tabs.
fn tab_bar_rows(app: &App, width: u16) -> std::ops::Range<u16> {
    let labels = app.tab_labels();
    let bar = TabBar::with_labels(app.theme, labels.iter().map(|(_, label)| label.clone()));
    1..1 + bar.height(width)
}

fn row_text(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
    let mut text = String::new();
    for x in buffer.area.x..buffer.area.x + buffer.area.width {
        if let Some(cell) = buffer.cell((x, y)) {
            text.push_str(cell.symbol());
        }
    }
    text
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
