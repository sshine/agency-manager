use std::path::{Path, PathBuf};
use std::process::Command;

use agency_manager_core::Kind;
use agency_manager_core::ops::{self, AddOptions, Context, RemoveOptions};
use agency_manager_core::paths::Paths;
use agency_manager_core::registry::Entry;
use agency_manager_core::status;

struct Fixture {
    dir: tempfile::TempDir,
    repo: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("skills/hello")).expect("mkdir");
        std::fs::write(
            repo.join("skills/hello/SKILL.md"),
            "---\nname: hello\ndescription: A demo skill.\nmetadata:\n  version: \"1.0\"\n---\n# Hello\n",
        )
        .expect("skill");
        std::fs::create_dir_all(repo.join("skills/think")).expect("mkdir");
        std::fs::write(
            repo.join("skills/think/SKILL.md"),
            "---\nname: think\ndescription: A thinking skill.\n---\n# Think\n",
        )
        .expect("skill");
        std::fs::create_dir_all(repo.join("agents")).expect("agents");
        std::fs::write(
            repo.join("agents/think.md"),
            "---\ndescription: Think hard.\nmode: subagent\n---\n# Think\n",
        )
        .expect("agent");
        std::fs::write(
            repo.join("agents/review.md"),
            "---\ndescription: Review code.\nmode: subagent\n---\n# Review\n",
        )
        .expect("agent");
        std::fs::create_dir_all(repo.join("plugins/turn-timer")).expect("plugin");
        std::fs::write(
            repo.join("plugins/turn-timer/package.json"),
            "{\"name\":\"turn-timer\",\"version\":\"0.1.0\",\"description\":\"A timer.\",\"exports\":{\"./tui\":\"./tui.tsx\"}}\n",
        )
        .expect("plugin");
        std::fs::write(
            repo.join("plugins/turn-timer/tui.tsx"),
            "export default 1;\n",
        )
        .expect("plugin entry");
        std::fs::create_dir_all(repo.join("plugins/hello")).expect("plugin");
        std::fs::write(
            repo.join("plugins/hello/package.json"),
            "{\"name\":\"hello\",\"version\":\"0.1.0\"}\n",
        )
        .expect("plugin");
        std::fs::write(repo.join("README.md"), "one\n").expect("readme");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "test@example.com"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "initial"]);
        Self { dir, repo }
    }

    fn context(&self) -> Context {
        let paths = Paths::resolve(
            Some(self.dir.path().join("root")),
            Some(self.dir.path().join("dest")),
            Some(self.dir.path().join("agents-dest")),
            Some(self.dir.path().join("plugins-dest")),
            Some(self.dir.path().join("cache")),
            Some(self.dir.path().join("state")),
        )
        .expect("paths");
        let ctx = Context::new(paths, false);
        ops::init(&ctx, true).expect("init");
        ctx
    }

    fn commit(&self, message: &str, path: &str, content: &str) {
        let target = self.repo.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
        std::fs::write(target, content).expect("write");
        git(&self.repo, &["add", "."]);
        git(&self.repo, &["commit", "-qm", message]);
    }

    fn head(&self) -> String {
        git_output(&self.repo, &["rev-parse", "HEAD"])
    }

    fn url(&self) -> String {
        format!("file://{}", self.repo.display())
    }
}

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .status()
        .expect("git");
    assert!(status.success(), "git {args:?}");
}

fn git_output(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git");
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn add_options(fixture: &Fixture, path: &str, kinds: Vec<Kind>) -> AddOptions {
    AddOptions {
        repo: fixture.url(),
        path: path.to_string(),
        kinds,
        as_id: None,
        branch: Some("main".to_string()),
        rev: None,
        no_fetch: false,
        no_install: false,
    }
}

fn add_hello(ctx: &Context, fixture: &Fixture, rev: Option<&str>) {
    let mut registry = ctx.load().expect("load");
    let mut options = add_options(fixture, "skills/hello", vec![Kind::Skill]);
    options.rev = rev.map(str::to_string);
    ops::add(ctx, options, &mut registry).expect("add");
}

#[test]
fn init_creates_the_three_kind_layout_and_schema_two_registry() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    for kind in Kind::ALL {
        assert!(ctx.paths.authored_dir(kind).is_dir(), "{kind} authored");
        assert!(ctx.paths.vendored_dir(kind).is_dir(), "{kind} vendored");
    }
    let text = std::fs::read_to_string(ctx.paths.registry()).expect("registry");
    assert!(text.contains("schema = 2"));
    assert!(text.contains("[skills]"));
    assert!(text.contains("[agents]"));
    assert!(text.contains("[plugins]"));
}

#[test]
fn add_discovers_and_vendors_all_three_kinds() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    let report =
        ops::add(&ctx, add_options(&fixture, ".", Vec::new()), &mut registry).expect("add");

    assert!(report.error.is_none());
    let labels: Vec<String> = report.entries.iter().map(Entry::label).collect();
    assert_eq!(
        labels,
        vec![
            "skill/hello",
            "skill/think",
            "agent/review",
            "agent/think",
            "plugin/hello",
            "plugin/turn-timer",
        ]
    );

    let registry = ctx.load().expect("registry");
    assert!(registry.get(Kind::Skill, "hello").is_some());
    assert!(registry.get(Kind::Skill, "think").is_some());
    assert!(registry.get(Kind::Agent, "think").is_some());
    assert!(registry.get(Kind::Agent, "review").is_some());
    assert!(registry.get(Kind::Plugin, "turn-timer").is_some());
    assert!(registry.get(Kind::Plugin, "hello").is_some());

    assert!(
        ctx.paths
            .asset_path(Kind::Skill, "vendored", "hello")
            .join("SKILL.md")
            .is_file()
    );
    assert!(
        ctx.paths
            .asset_path(Kind::Agent, "vendored", "think")
            .is_file()
    );
    assert!(
        ctx.paths
            .asset_path(Kind::Plugin, "vendored", "turn-timer")
            .join("package.json")
            .is_file()
    );

    // Cross-kind duplicates keep plain ids and land in different linkfarms.
    assert!(ctx.paths.dest().join("hello").is_symlink());
    assert!(ctx.paths.dest_for(Kind::Plugin).join("hello").is_symlink());
    assert!(
        ctx.paths
            .dest_for(Kind::Agent)
            .join("think.md")
            .is_symlink()
    );

    let statuses = ops::list(&ctx, &registry, &[], &[], false, false).expect("list");
    assert_eq!(statuses.len(), 6);
    assert!(
        statuses
            .iter()
            .all(|status| status.link == agency_manager_core::install::LinkState::Linked)
    );
}

#[test]
fn a_same_kind_collision_gets_a_repository_prefixed_id() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    add_hello(&ctx, &fixture, None);

    // A second repository with the same skill name.
    let other = fixture.dir.path().join("other");
    std::fs::create_dir_all(other.join("skills/hello")).expect("mkdir");
    std::fs::write(
        other.join("skills/hello/SKILL.md"),
        "---\nname: hello\ndescription: Another hello.\n---\n",
    )
    .expect("skill");
    git(&other, &["init", "-q", "-b", "main"]);
    git(&other, &["config", "user.email", "test@example.com"]);
    git(&other, &["config", "user.name", "Test"]);
    git(&other, &["add", "."]);
    git(&other, &["commit", "-qm", "initial"]);

    let mut registry = ctx.load().expect("registry");
    ops::add(
        &ctx,
        AddOptions {
            repo: format!("file://{}", other.display()),
            path: "skills/hello".to_string(),
            kinds: vec![Kind::Skill],
            as_id: None,
            branch: None,
            rev: None,
            no_fetch: false,
            no_install: false,
        },
        &mut registry,
    )
    .expect("add");

    let registry = ctx.load().expect("registry");
    let entry = registry
        .get(Kind::Skill, "other-hello")
        .expect("prefixed id");
    assert_eq!(entry.logical_name(), "hello");
    assert!(
        ctx.paths
            .asset_path(Kind::Skill, "vendored", "other-hello")
            .join("SKILL.md")
            .is_file()
    );
}

#[test]
fn as_sets_the_id_for_a_single_asset_and_is_rejected_for_collections() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    let mut options = add_options(&fixture, "skills/hello", vec![Kind::Skill]);
    options.as_id = Some("greeting".to_string());
    ops::add(&ctx, options, &mut registry).expect("add");
    assert!(
        ctx.load()
            .expect("registry")
            .get(Kind::Skill, "greeting")
            .is_some()
    );

    let mut registry = ctx.load().expect("registry");
    let mut options = add_options(&fixture, ".", vec![Kind::Skill]);
    options.as_id = Some("everything".to_string());
    let declared = ops::declare_repo(&ctx, &options, &mut registry).expect("declare");
    let report = ops::resolve_repo(
        &ctx,
        &mut registry,
        &declared.id,
        &[Kind::Skill],
        options.as_id.as_deref(),
        false,
        true,
    );
    assert!(report.error.is_some());
}

#[test]
fn resolution_uses_exact_id_then_logical_name_and_reports_ambiguities() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    ops::add(&ctx, add_options(&fixture, ".", Vec::new()), &mut registry).expect("add");
    let registry = ctx.load().expect("registry");

    let error = registry.resolve("think", &[]).expect_err("ambiguous");
    let message = error.to_string();
    assert!(message.contains("agent/think"), "{message}");
    assert!(message.contains("skill/think"), "{message}");
    assert!(message.contains("pass --kind"), "{message}");

    assert_eq!(
        registry
            .resolve("think", &[Kind::Agent])
            .expect("agent")
            .kind,
        Kind::Agent
    );

    // A unique logical name resolves to the disambiguated id.
    let mut registry = ctx.load().expect("registry");
    registry
        .insert(
            Entry::vendored(
                Kind::Plugin,
                "mped-skills-justfile-hygiene",
                "vendored",
                "eisbaw/mped-skills",
                "skills/justfile-hygiene",
                "main",
                "abc123",
            )
            .with_name(Some("justfile-hygiene".to_string())),
        )
        .expect("insert");
    registry.save().expect("save");
    let registry = ctx.load().expect("registry");
    assert_eq!(
        registry
            .resolve("justfile-hygiene", &[])
            .expect("logical")
            .id,
        "mped-skills-justfile-hygiene"
    );
}

#[test]
fn behind_counts_separate_repo_and_path_commits() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let first = fixture.head();
    add_hello(&ctx, &fixture, Some(&first));

    fixture.commit("unrelated", "README.md", "two\n");
    fixture.commit(
        "skill change",
        "skills/hello/SKILL.md",
        "---\nname: hello\ndescription: A demo skill.\n---\n# Hello\nBe kind.\n",
    );

    let registry = ctx.load().expect("registry");
    let statuses = ops::list(&ctx, &registry, &[], &[Kind::Skill], true, false).expect("status");
    let upstream = statuses[0].upstream.as_ref().expect("upstream");
    assert_eq!(
        upstream,
        &agency_manager_core::git::Upstream::Behind { repo: 2, path: 1 }
    );
}

#[test]
fn agent_and_plugin_behind_counts_use_the_asset_path() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    ops::add(
        &ctx,
        add_options(&fixture, ".", vec![Kind::Agent, Kind::Plugin]),
        &mut registry,
    )
    .expect("add");

    fixture.commit("unrelated", "README.md", "two\n");
    fixture.commit(
        "agent change",
        "agents/review.md",
        "---\ndescription: Review closely.\nmode: subagent\n---\n",
    );
    fixture.commit(
        "plugin change",
        "plugins/turn-timer/tui.tsx",
        "export default 2;\n",
    );

    let registry = ctx.load().expect("registry");
    let statuses = ops::list(&ctx, &registry, &[], &[], true, false).expect("status");
    let review = statuses
        .iter()
        .find(|status| status.kind == Kind::Agent && status.id == "review")
        .expect("review");
    assert_eq!(
        review.upstream,
        Some(agency_manager_core::git::Upstream::Behind { repo: 3, path: 1 })
    );
    let timer = statuses
        .iter()
        .find(|status| status.kind == Kind::Plugin && status.id == "turn-timer")
        .expect("timer");
    assert_eq!(
        timer.upstream,
        Some(agency_manager_core::git::Upstream::Behind { repo: 3, path: 1 })
    );
}

#[test]
fn update_moves_the_pin_and_revendors_every_kind() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    ops::add(&ctx, add_options(&fixture, ".", Vec::new()), &mut registry).expect("add");
    fixture.commit("unrelated", "README.md", "two\n");
    fixture.commit(
        "asset changes",
        "skills/hello/SKILL.md",
        "---\nname: hello\ndescription: A demo skill.\n---\n# Hello\nBe kind.\n",
    );
    fixture.commit(
        "agent change",
        "agents/think.md",
        "---\ndescription: Think harder.\nmode: subagent\n---\n",
    );
    fixture.commit(
        "plugin change",
        "plugins/turn-timer/tui.tsx",
        "export default 3;\n",
    );

    let mut registry = ctx.load().expect("registry");
    let outcomes = ops::update(
        &ctx,
        &mut registry,
        &[],
        &[],
        ops::UpdateOptions {
            to: None,
            branch: None,
            no_fetch: false,
            dry_run: false,
            no_install: false,
        },
    )
    .expect("update");
    assert_eq!(outcomes.len(), 6);

    let registry = ctx.load().expect("registry");
    let head = fixture.head();
    assert_eq!(
        registry.get(Kind::Skill, "hello").expect("skill").rev(),
        Some(head.as_str())
    );
    assert_eq!(
        registry.get(Kind::Agent, "think").expect("agent").rev(),
        Some(head.as_str())
    );
    assert_eq!(
        registry
            .get(Kind::Plugin, "turn-timer")
            .expect("plugin")
            .rev(),
        Some(head.as_str())
    );
    assert!(
        std::fs::read_to_string(ctx.paths.asset_path(Kind::Agent, "vendored", "think"))
            .expect("agent")
            .contains("Think harder.")
    );
    assert!(
        std::fs::read_to_string(
            ctx.paths
                .asset_path(Kind::Plugin, "vendored", "turn-timer")
                .join("tui.tsx")
        )
        .expect("plugin")
        .contains("3")
    );
}

#[test]
fn sync_check_detects_local_drift_and_sync_repairs_it() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    add_hello(&ctx, &fixture, None);

    let skill_file = ctx
        .paths
        .asset_path(Kind::Skill, "vendored", "hello")
        .join("SKILL.md");
    std::fs::write(&skill_file, "tampered").expect("tamper");

    let mut registry = ctx.load().expect("registry");
    let checked = ops::sync(&ctx, &mut registry, &[], &[Kind::Skill], true, false).expect("check");
    assert_eq!(
        checked[0].state,
        agency_manager_core::vendor::VendoredState::Changed
    );

    ops::sync(&ctx, &mut registry, &[], &[Kind::Skill], false, false).expect("sync");
    let checked = ops::sync(&ctx, &mut registry, &[], &[Kind::Skill], true, false).expect("check");
    assert_eq!(
        checked[0].state,
        agency_manager_core::vendor::VendoredState::Current
    );
}

#[test]
fn install_refuses_a_real_directory_and_adopt_moves_it() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    add_hello(&ctx, &fixture, None);

    std::fs::remove_file(ctx.paths.dest().join("hello")).expect("unlink");
    std::fs::create_dir_all(ctx.paths.dest().join("hello")).expect("real dir");
    std::fs::write(
        ctx.paths.dest().join("hello/SKILL.md"),
        "---\nname: hello\ndescription: Real copy.\n---\n",
    )
    .expect("skill");

    let registry = ctx.load().expect("registry");
    let report = ops::install_assets(&ctx, &registry, &[], &[], false, true).expect("install");
    assert!(!report.conflicts.is_empty());

    let mut registry = ctx.load().expect("registry");
    ops::adopt(&ctx, &mut registry, "hello", Some(Kind::Skill), None, false)
        .expect_err("already registered");

    std::fs::remove_dir_all(ctx.paths.dest().join("hello")).expect("remove");
    std::fs::create_dir_all(ctx.paths.dest().join("real-skill")).expect("real dir");
    std::fs::write(
        ctx.paths.dest().join("real-skill/SKILL.md"),
        "---\nname: real-skill\ndescription: Real.\n---\n",
    )
    .expect("skill");
    ops::adopt(&ctx, &mut registry, "real-skill", None, None, false).expect("adopt");
    assert!(
        ctx.paths
            .asset_path(Kind::Skill, "authored", "real-skill")
            .is_dir()
    );
    assert!(ctx.paths.dest().join("real-skill").is_symlink());
}

#[test]
fn adopt_detects_an_agent_file_and_a_plugin_directory() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");

    std::fs::create_dir_all(ctx.paths.dest_for(Kind::Agent)).expect("agents");
    std::fs::write(
        ctx.paths.dest_for(Kind::Agent).join("mine.md"),
        "---\ndescription: Mine.\nmode: subagent\n---\n",
    )
    .expect("agent");
    ops::adopt(&ctx, &mut registry, "mine", None, None, false).expect("adopt agent");
    assert!(
        ctx.paths
            .asset_path(Kind::Agent, "authored", "mine")
            .is_file()
    );

    let plugin = ctx.paths.dest_for(Kind::Plugin).join("mine");
    std::fs::create_dir_all(&plugin).expect("plugin");
    std::fs::write(plugin.join("package.json"), "{\"name\":\"mine\"}\n").expect("package");
    ops::adopt(&ctx, &mut registry, "mine", None, None, false).expect("adopt plugin");
    assert!(
        ctx.paths
            .asset_path(Kind::Plugin, "authored", "mine")
            .join("package.json")
            .is_file()
    );
}

#[test]
fn installing_one_asset_keeps_every_other_link() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("alpha");
    ops::new_asset(&ctx, &mut registry, Kind::Agent, "beta", "Beta.", false).expect("beta");
    assert!(ctx.paths.dest().join("alpha").is_symlink());
    assert!(ctx.paths.dest_for(Kind::Agent).join("beta.md").is_symlink());

    let report = ops::install_assets(
        &ctx,
        &registry,
        &["alpha".to_string()],
        &[Kind::Skill],
        false,
        true,
    )
    .expect("install");
    assert!(report.pruned.is_empty());
    assert!(ctx.paths.dest().join("alpha").is_symlink());
    assert!(ctx.paths.dest_for(Kind::Agent).join("beta.md").is_symlink());
}

#[test]
fn a_full_install_prunes_links_in_every_kind_whose_asset_is_gone() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("alpha");
    ops::new_asset(&ctx, &mut registry, Kind::Agent, "beta", "Beta.", false).expect("beta");
    ops::new_asset(&ctx, &mut registry, Kind::Plugin, "gamma", "Gamma.", false).expect("gamma");

    let keys: Vec<(Kind, String)> = registry
        .entries()
        .map(|entry| (entry.kind, entry.id.clone()))
        .collect();
    for (kind, id) in keys {
        registry.remove(kind, &id);
    }
    registry.save().expect("save");

    // Unregistered but present assets are not stale.
    let report = ops::install_assets(&ctx, &registry, &[], &[], false, true).expect("install");
    assert!(report.pruned.is_empty());
    assert!(ctx.paths.dest().join("alpha").is_symlink());

    std::fs::remove_dir_all(ctx.paths.asset_path(Kind::Skill, "authored", "alpha"))
        .expect("remove skill");
    std::fs::remove_file(ctx.paths.asset_path(Kind::Agent, "authored", "beta"))
        .expect("remove agent");
    std::fs::remove_dir_all(ctx.paths.asset_path(Kind::Plugin, "authored", "gamma"))
        .expect("remove plugin");

    let report = ops::install_assets(&ctx, &registry, &[], &[], false, true).expect("install");
    assert_eq!(report.pruned.len(), 3, "{:?}", report.pruned);
    assert!(!ctx.paths.dest().join("alpha").exists());
    assert!(!ctx.paths.dest_for(Kind::Agent).join("beta.md").exists());
    assert!(!ctx.paths.dest_for(Kind::Plugin).join("gamma").exists());
}

#[test]
fn a_collection_repository_adds_every_asset() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    let report =
        ops::add(&ctx, add_options(&fixture, ".", Vec::new()), &mut registry).expect("add");
    assert!(report.error.is_none());
    assert_eq!(report.entries.len(), 6);
}

#[test]
fn a_repository_without_assets_is_kept_as_an_empty_repository() {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path().join("empty");
    std::fs::create_dir_all(&repo).expect("mkdir");
    std::fs::write(repo.join("README.md"), "nothing to see\n").expect("readme");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "initial"]);

    let paths = Paths::resolve(
        Some(dir.path().join("root")),
        Some(dir.path().join("dest")),
        Some(dir.path().join("agents-dest")),
        Some(dir.path().join("plugins-dest")),
        Some(dir.path().join("cache")),
        Some(dir.path().join("state")),
    )
    .expect("paths");
    let ctx = Context::new(paths, false);
    ops::init(&ctx, true).expect("init");

    let mut registry = ctx.load().expect("registry");
    let report = ops::add(
        &ctx,
        AddOptions {
            repo: format!("file://{}", repo.display()),
            path: ".".to_string(),
            kinds: Vec::new(),
            as_id: None,
            branch: None,
            rev: None,
            no_fetch: false,
            no_install: false,
        },
        &mut registry,
    )
    .expect("add");

    assert!(report.error.is_none());
    assert!(report.entries.is_empty());
    assert!(report.note.is_some());

    let registry = ctx.load().expect("registry");
    let entry = registry
        .get(Kind::Skill, "empty")
        .expect("repository entry");
    assert!(entry.is_repo());
}

#[test]
fn an_unreachable_repository_stays_as_a_faulty_entry() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");

    let missing = format!("file://{}", fixture.dir.path().join("missing").display());
    let entry = ops::declare_repo(
        &ctx,
        &AddOptions {
            repo: missing,
            path: ".".to_string(),
            kinds: Vec::new(),
            as_id: None,
            branch: None,
            rev: None,
            no_fetch: false,
            no_install: false,
        },
        &mut registry,
    )
    .expect("declare");

    let report = ops::resolve_repo(
        &ctx,
        &mut registry,
        &entry.id,
        &Kind::ALL,
        None,
        true,
        false,
    );
    assert!(report.error.is_some());

    let registry = ctx.load().expect("registry");
    let entry = registry.get(Kind::Skill, "missing").expect("faulty entry");
    assert!(entry.is_repo());
    assert!(entry.repo_error().is_some());

    let report = ops::install_assets(&ctx, &registry, &[], &[], false, true).expect("install");
    assert!(report.conflicts.is_empty());
    let statuses = ops::list(&ctx, &registry, &[], &[], false, false).expect("list");
    assert!(statuses.iter().any(|status| status.is_repo()));
}

#[test]
fn the_repository_ships_the_manage_skills_skill() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills")
        .join(ops::SELF_SKILL_NAME)
        .join("SKILL.md");
    let content = std::fs::read_to_string(&path).expect("skill file");
    let meta = agency_manager_core::skill::parse_meta(&content).expect("frontmatter");
    assert_eq!(meta.name.as_deref(), Some(ops::SELF_SKILL_NAME));
    assert_eq!(ops::SELF_SKILL_PATH, "skills/manage-skills");
    assert!(meta.description.is_some());
    assert!(content.contains("agency-manager"));
}

#[test]
fn the_self_skill_is_not_vendored_twice() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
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

    let report = ops::add_self_skill(&ctx, &mut registry).expect("self skill");
    assert!(report.error.is_none());
    assert!(report.entries.is_empty());
    assert!(
        report
            .note
            .as_deref()
            .is_some_and(|note| note.contains("already registered"))
    );
}

#[test]
fn upstreams_group_assets_across_kinds_and_unlink_them_collectively() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let repo = "git@github.com:sshine/skills.git";
    let mut registry = ctx.load().expect("registry");

    for (kind, id) in [
        (Kind::Skill, "alpha"),
        (Kind::Skill, "beta"),
        (Kind::Agent, "gamma"),
        (Kind::Plugin, "delta"),
    ] {
        let path = ctx.paths.asset_path(kind, "vendored", id);
        match kind {
            Kind::Skill => {
                std::fs::create_dir_all(&path).expect("skill");
                std::fs::write(path.join("SKILL.md"), "---\nname: x\n---\n").expect("file");
            }
            Kind::Agent => {
                std::fs::write(&path, "---\ndescription: x\n---\n").expect("file");
            }
            Kind::Plugin => {
                std::fs::create_dir_all(&path).expect("plugin");
                std::fs::write(path.join("package.json"), "{}").expect("file");
            }
        }
        registry
            .insert(Entry::vendored(
                kind,
                id,
                "vendored",
                repo,
                id,
                "main",
                "0123456789abcdef",
            ))
            .expect("insert");
    }
    registry.save().expect("save");
    ops::install_assets(&ctx, &registry, &[], &[], false, false).expect("install");

    let groups = ops::upstreams(&ctx, &registry).expect("upstreams");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].repo, repo);
    assert_eq!(groups[0].asset_count(), 4);
    assert_eq!(groups[0].linked_count(), 4);

    let report = ops::unlink_upstream(&ctx, &registry, "sshine/skills", false).expect("unlink");
    assert_eq!(report.names.len(), 4);
    assert_eq!(report.install.removed.len(), 4);
    for (kind, id) in [
        (Kind::Skill, "alpha"),
        (Kind::Agent, "gamma"),
        (Kind::Plugin, "delta"),
    ] {
        assert!(!ctx.paths.dest_for(kind).join(kind.link_name(id)).exists());
    }
    let registry = ctx.load().expect("registry");
    assert!(registry.get(Kind::Skill, "alpha").is_some());
}

#[test]
fn new_register_and_remove_work_for_all_three_kinds() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");

    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Skill,
        "skill-one",
        "Skill.",
        false,
    )
    .expect("skill");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Agent,
        "agent-one",
        "Agent.",
        false,
    )
    .expect("agent");
    ops::new_asset(
        &ctx,
        &mut registry,
        Kind::Plugin,
        "plugin-one",
        "Plugin.",
        false,
    )
    .expect("plugin");

    assert!(
        ctx.paths
            .asset_path(Kind::Skill, "authored", "skill-one")
            .join("SKILL.md")
            .is_file()
    );
    let agent = std::fs::read_to_string(ctx.paths.asset_path(Kind::Agent, "authored", "agent-one"))
        .expect("agent");
    assert!(agent.contains("mode: subagent"));
    let package = ctx
        .paths
        .asset_path(Kind::Plugin, "authored", "plugin-one")
        .join("package.json");
    let text = std::fs::read_to_string(&package).expect("package");
    assert!(text.contains("\"./tui\": \"./tui.tsx\""));
    assert!(
        ctx.paths
            .asset_path(Kind::Plugin, "authored", "plugin-one")
            .join("tui.tsx")
            .is_file()
    );

    assert!(ctx.paths.dest().join("skill-one").is_symlink());
    assert!(
        ctx.paths
            .dest_for(Kind::Agent)
            .join("agent-one.md")
            .is_symlink()
    );
    assert!(
        ctx.paths
            .dest_for(Kind::Plugin)
            .join("plugin-one")
            .is_symlink()
    );

    // A stray asset is discovered but unregistered, then registered by kind.
    std::fs::create_dir_all(ctx.paths.asset_path(Kind::Skill, "authored", "stray")).expect("stray");
    std::fs::write(
        ctx.paths
            .asset_path(Kind::Skill, "authored", "stray")
            .join("SKILL.md"),
        "---\nname: stray\ndescription: Stray.\n---\n",
    )
    .expect("skill");
    let statuses = status::local(&ctx.paths, &ctx.load().expect("registry")).expect("local");
    assert!(statuses.iter().any(|s| s.id == "stray" && !s.registered));
    ops::register(&ctx, &mut registry, "stray", Some(Kind::Skill), None, false).expect("register");
    assert!(ctx.paths.dest().join("stray").is_symlink());

    let outcomes = ops::remove(
        &ctx,
        &mut registry,
        &["stray".to_string()],
        &[Kind::Skill],
        RemoveOptions {
            keep_files: false,
            delete_files: true,
            no_uninstall: false,
        },
    )
    .expect("remove");
    assert!(outcomes[0].files_deleted);
    assert!(
        !ctx.paths
            .asset_path(Kind::Skill, "authored", "stray")
            .exists()
    );
    assert!(!ctx.paths.dest().join("stray").exists());
}

#[test]
fn edit_opens_the_primary_file_per_kind() {
    let fixture = Fixture::new();
    let ctx = fixture.context();
    let mut registry = ctx.load().expect("registry");
    ops::new_asset(&ctx, &mut registry, Kind::Skill, "s", "S.", false).expect("skill");
    ops::new_asset(&ctx, &mut registry, Kind::Agent, "a", "A.", false).expect("agent");
    ops::new_asset(&ctx, &mut registry, Kind::Plugin, "p", "P.", false).expect("plugin");

    assert!(
        ops::asset_file(&ctx, &registry, "s", &[])
            .expect("s")
            .ends_with("SKILL.md")
    );
    assert!(
        ops::asset_file(&ctx, &registry, "a", &[])
            .expect("a")
            .ends_with("a.md")
    );
    assert!(
        ops::asset_file(&ctx, &registry, "p", &[])
            .expect("p")
            .ends_with("tui.tsx")
    );

    std::fs::remove_file(
        ctx.paths
            .asset_path(Kind::Plugin, "authored", "p")
            .join("tui.tsx"),
    )
    .expect("remove");
    assert!(
        ops::asset_file(&ctx, &registry, "p", &[])
            .expect("p")
            .ends_with("package.json")
    );
}
