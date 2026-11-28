use std::path::{Path, PathBuf};
use std::process::Command;

use assert_cmd::prelude::*;
use predicates::prelude::*;
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    repo: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("skills/hello")).expect("mkdir");
        std::fs::write(
            repo.join("skills/hello/SKILL.md"),
            "---\nname: hello\ndescription: A demo skill.\n---\n# Hello\n",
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
            "---\ndescription: Think hard.\nmode: subagent\n---\n",
        )
        .expect("agent");
        std::fs::create_dir_all(repo.join("plugins/turn-timer")).expect("plugin");
        std::fs::write(
            repo.join("plugins/turn-timer/package.json"),
            "{\"name\":\"turn-timer\",\"exports\":{\"./tui\":\"./tui.tsx\"}}\n",
        )
        .expect("plugin");
        std::fs::write(
            repo.join("plugins/turn-timer/tui.tsx"),
            "export default 1;\n",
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

    fn commit(&self, message: &str, path: &str, content: &str) {
        let target = self.repo.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
        std::fs::write(target, content).expect("write");
        git(&self.repo, &["add", "."]);
        git(&self.repo, &["commit", "-qm", message]);
    }

    fn url(&self) -> String {
        format!("file://{}", self.repo.display())
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("root")
    }

    fn dest(&self) -> PathBuf {
        self.dir.path().join("dest")
    }

    fn agents_dest(&self) -> PathBuf {
        self.dir.path().join("agents-dest")
    }

    fn plugins_dest(&self) -> PathBuf {
        self.dir.path().join("plugins-dest")
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn command(&self) -> Command {
        let mut command = Command::cargo_bin("agency-manager").expect("binary");
        command
            .arg("--root")
            .arg(self.root())
            .arg("--dest")
            .arg(self.dest())
            .arg("--agents-dest")
            .arg(self.agents_dest())
            .arg("--plugins-dest")
            .arg(self.plugins_dest())
            .arg("--cache-dir")
            .arg(self.cache())
            .arg("--state-dir")
            .arg(self.state())
            .arg("--no-color");
        command
    }

    /// Write a registry with vendored assets of all three kinds and link them.
    fn seed_vendored(&self, repo: &str) {
        let skill = self.root().join("skills/vendored/alpha");
        std::fs::create_dir_all(&skill).expect("skill dir");
        std::fs::write(
            skill.join("SKILL.md"),
            "---\nname: alpha\ndescription: Seeded.\n---\n",
        )
        .expect("skill");

        let agent = self.root().join("agents/vendored/beta.md");
        std::fs::create_dir_all(agent.parent().expect("parent")).expect("agent dir");
        std::fs::write(&agent, "---\ndescription: Seeded.\n---\n").expect("agent");

        let plugin = self.root().join("plugins/vendored/gamma");
        std::fs::create_dir_all(&plugin).expect("plugin dir");
        std::fs::write(plugin.join("package.json"), "{\"name\":\"gamma\"}\n").expect("plugin");

        let toml = format!(
            "schema = 2\n\n[skills.alpha]\nsource = \"vendored\"\nrepo = \"{repo}\"\npath = \"alpha\"\nbranch = \"main\"\nrev = \"0123456789abcdef\"\n\n[agents.beta]\nsource = \"vendored\"\nrepo = \"{repo}\"\npath = \"agents/beta.md\"\nbranch = \"main\"\nrev = \"0123456789abcdef\"\n\n[plugins.gamma]\nsource = \"vendored\"\nrepo = \"{repo}\"\npath = \"plugins/gamma\"\nbranch = \"main\"\nrev = \"0123456789abcdef\"\n"
        );
        std::fs::write(self.root().join("agency.toml"), toml).expect("registry");
        self.command().arg("install").assert().success();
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

#[test]
fn help_lists_the_full_command_set() {
    let mut command = Command::cargo_bin("agency-manager").expect("binary");
    command
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("add"))
        .stdout(predicate::str::contains("sync"))
        .stdout(predicate::str::contains("update"))
        .stdout(predicate::str::contains("adopt"))
        .stdout(predicate::str::contains("upstreams"))
        .stdout(predicate::str::contains("tui"));
}

#[test]
fn init_add_status_update_and_json() {
    let fixture = Fixture::new();
    fixture
        .command()
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("agency.toml"));

    for kind in ["skills", "agents", "plugins"] {
        assert!(
            fixture.root().join(kind).join("authored").is_dir(),
            "{kind}/authored"
        );
    }

    fixture
        .command()
        .args(["add", &fixture.url(), "skills/hello"])
        .assert()
        .success()
        .stdout(predicate::str::contains("added skill/hello"))
        .stdout(predicate::str::contains("linked").not());

    // Vendor-only is the default; linking is an explicit second step.
    assert!(!fixture.dest().join("hello").exists());
    fixture
        .command()
        .args(["install", "hello"])
        .assert()
        .success();
    assert!(fixture.dest().join("hello").is_symlink());

    fixture
        .command()
        .args(["status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("KIND"))
        .stdout(predicate::str::contains("skill"))
        .stdout(predicate::str::contains("hello"))
        .stdout(predicate::str::contains("0/0"));

    fixture.commit("unrelated", "README.md", "two\n");
    fixture.commit(
        "skill change",
        "skills/hello/SKILL.md",
        "---\nname: hello\ndescription: A demo skill.\n---\n# Hello\nBe kind.\n",
    );

    fixture
        .command()
        .args(["status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("2/1"));

    fixture
        .command()
        .args(["update"])
        .assert()
        .success()
        .stdout(predicate::str::contains("updated skill/hello"));

    fixture
        .command()
        .args(["status", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"kind\": \"skill\""))
        .stdout(predicate::str::contains("\"behind\": null"))
        .stdout(predicate::str::contains("\"upstream\": \"current\""));
}

#[test]
fn add_links_all_kinds_only_when_asked() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();

    fixture
        .command()
        .args(["add", &fixture.url(), ".", "--link"])
        .assert()
        .success()
        .stdout(predicate::str::contains("linked skill/hello"))
        .stdout(predicate::str::contains("linked agent/think"))
        .stdout(predicate::str::contains("linked plugin/turn-timer"));
    assert!(fixture.dest().join("hello").is_symlink());
    assert!(fixture.agents_dest().join("think.md").is_symlink());
    assert!(fixture.plugins_dest().join("turn-timer").is_symlink());
}

#[test]
fn kind_narrows_discovery_and_ambiguity_resolution() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();

    fixture
        .command()
        .args(["add", &fixture.url(), ".", "--kind", "agent"])
        .assert()
        .success()
        .stdout(predicate::str::contains("agent/think"))
        .stdout(predicate::str::contains("skill/").not());
    assert!(
        !fixture.root().join("skills/vendored/hello").exists(),
        "no skills were vendored"
    );

    fixture
        .command()
        .args(["add", &fixture.url(), "skills/think"])
        .assert()
        .success();

    // skill/think and agent/think share the id `think`.
    fixture
        .command()
        .args(["status", "think"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("agent/think"))
        .stderr(predicate::str::contains("skill/think"))
        .stderr(predicate::str::contains("pass --kind"));

    fixture
        .command()
        .args(["status", "think", "--kind", "agent"])
        .assert()
        .success()
        .stdout(predicate::str::contains("think"))
        .stdout(predicate::str::contains("skill").not());
}

#[test]
fn as_names_a_single_discovered_asset() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();

    fixture
        .command()
        .args(["add", &fixture.url(), "skills/hello", "--as", "greeting"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skill/greeting"));
    fixture
        .command()
        .args(["list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"id\": \"greeting\""))
        .stdout(predicate::str::contains("\"name\": \"hello\""));
}

#[test]
fn new_scaffolds_all_three_kinds() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();

    fixture
        .command()
        .args(["new", "skill-one", "--kind", "skill"])
        .assert()
        .success();
    fixture
        .command()
        .args(["new", "agent-one", "--kind", "agent"])
        .assert()
        .success();
    fixture
        .command()
        .args(["new", "plugin-one", "--kind", "plugin"])
        .assert()
        .success();

    assert!(
        fixture
            .root()
            .join("skills/authored/skill-one/SKILL.md")
            .is_file()
    );
    let agent = std::fs::read_to_string(fixture.root().join("agents/authored/agent-one.md"))
        .expect("agent");
    assert!(agent.contains("mode: subagent"));
    assert!(
        fixture
            .root()
            .join("plugins/authored/plugin-one/package.json")
            .is_file()
    );
    assert!(
        fixture
            .root()
            .join("plugins/authored/plugin-one/tui.tsx")
            .is_file()
    );
    assert!(fixture.dest().join("skill-one").is_symlink());
    assert!(fixture.agents_dest().join("agent-one.md").is_symlink());
    assert!(fixture.plugins_dest().join("plugin-one").is_symlink());
}

#[test]
fn upstreams_lists_repositories_and_unlinks_one_as_a_group() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();
    fixture.seed_vendored("git@github.com:sshine/skills.git");

    fixture
        .command()
        .arg("upstreams")
        .assert()
        .success()
        .stdout(predicate::str::contains("git@github.com:sshine/skills.git"))
        .stdout(predicate::str::contains("ASSETS"))
        .stdout(predicate::str::contains("LINKED"));

    fixture
        .command()
        .args(["upstreams", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"assets\": 3"))
        .stdout(predicate::str::contains("\"linked\": 3"));

    fixture
        .command()
        .args(["upstreams", "unlink", "sshine/skills", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("would unlink 3 asset(s)"));
    assert!(fixture.dest().join("alpha").is_symlink());

    fixture
        .command()
        .args(["upstreams", "unlink", "sshine/skills"])
        .assert()
        .success()
        .stdout(predicate::str::contains("unlinked 3 asset(s)"));
    assert!(!fixture.dest().join("alpha").exists());
    assert!(!fixture.agents_dest().join("beta.md").exists());
    assert!(!fixture.plugins_dest().join("gamma").exists());
    assert!(
        fixture
            .root()
            .join("skills/vendored/alpha/SKILL.md")
            .is_file(),
        "unlinking keeps the vendored files"
    );
}

#[test]
fn an_unknown_upstream_is_a_clear_error() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();

    fixture
        .command()
        .args(["upstreams", "unlink", "nobody/nothing"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("no upstream matching"));
}

#[test]
fn sync_check_exits_nonzero_on_drift() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();
    fixture
        .command()
        .args(["add", &fixture.url(), "skills/hello"])
        .assert()
        .success();

    std::fs::write(
        fixture.root().join("skills/vendored/hello/SKILL.md"),
        "tampered",
    )
    .expect("tamper");

    fixture
        .command()
        .args(["sync", "--check"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("changed"));

    fixture.command().args(["sync"]).assert().success();

    fixture
        .command()
        .args(["sync", "--check"])
        .assert()
        .success()
        .stdout(predicate::str::contains("in sync"));
}

#[test]
fn install_reports_a_real_directory_conflict() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();
    fixture
        .command()
        .args(["add", &fixture.url(), "skills/hello", "--no-install"])
        .assert()
        .success();

    std::fs::create_dir_all(fixture.dest().join("hello")).expect("real dir");
    std::fs::write(
        fixture.dest().join("hello/SKILL.md"),
        "---\nname: hello\ndescription: Real.\n---\n",
    )
    .expect("skill");

    fixture
        .command()
        .arg("install")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("conflict"));

    std::fs::remove_dir_all(fixture.dest().join("hello")).expect("remove");
    std::fs::create_dir_all(fixture.dest().join("real")).expect("real dir");
    std::fs::write(
        fixture.dest().join("real/SKILL.md"),
        "---\nname: real\ndescription: Real.\n---\n",
    )
    .expect("skill");

    fixture
        .command()
        .args(["adopt", "real"])
        .assert()
        .success()
        .stdout(predicate::str::contains("adopted skill/real"));

    assert!(fixture.dest().join("real").is_symlink());
    assert!(
        fixture
            .root()
            .join("skills/authored/real/SKILL.md")
            .is_file()
    );
}

#[test]
fn a_faulty_repository_is_kept_and_reported() {
    let fixture = Fixture::new();
    fixture.command().arg("init").assert().success();

    let missing = format!("file://{}", fixture.dir.path().join("missing").display());
    fixture
        .command()
        .args(["add", &missing])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("kept faulty repository"));

    fixture
        .command()
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("faulty"));
}

#[test]
fn no_arguments_in_a_pipe_prints_help() {
    let fixture = Fixture::new();
    fixture
        .command()
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage: agency-manager"));
}

/// A fixture whose paths are supplied only through the environment, the way a
/// test of an installed binary has to isolate itself from the real home.
struct EnvFixture {
    dir: TempDir,
    home: PathBuf,
    root: PathBuf,
    dest: PathBuf,
    agents_dest: PathBuf,
    plugins_dest: PathBuf,
    cache: PathBuf,
    state: PathBuf,
}

impl EnvFixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("home");
        Self {
            root: dir.path().join("managed"),
            dest: dir.path().join("active"),
            agents_dest: dir.path().join("active-agents"),
            plugins_dest: dir.path().join("active-plugins"),
            cache: dir.path().join("cache"),
            state: dir.path().join("state"),
            home,
            dir,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::cargo_bin("agency-manager").expect("binary");
        command
            .env("HOME", &self.home)
            .env("AGENCY_MANAGER_ROOT", &self.root)
            .env("AGENCY_MANAGER_DEST", &self.dest)
            .env("AGENCY_MANAGER_AGENTS_DEST", &self.agents_dest)
            .env("AGENCY_MANAGER_PLUGINS_DEST", &self.plugins_dest)
            .env("AGENCY_MANAGER_CACHE_DIR", &self.cache)
            .env("AGENCY_MANAGER_STATE_DIR", &self.state)
            // The dedicated variables must win over the XDG fallbacks.
            .env("XDG_CACHE_HOME", self.dir.path().join("xdg-cache"))
            .env("XDG_STATE_HOME", self.dir.path().join("xdg-state"))
            .env("XDG_CONFIG_HOME", self.dir.path().join("xdg-config"))
            .arg("--no-color");
        command
    }

    fn init(&self) {
        self.command().args(["init", "--no-git"]).assert().success();
    }

    fn new_asset(&self, kind: &str, id: &str) {
        self.command()
            .args(["new", id, "--kind", kind, "--description", "Only a test."])
            .assert()
            .success();
    }

    /// Drive the real dashboard through a pseudo-terminal, returning `false`
    /// when the environment has no usable `script` command.
    fn tui(&self, keys: &[u8]) -> bool {
        use std::io::Write;
        use std::process::Stdio;
        use std::time::{Duration, Instant};

        if !Command::new("script")
            .args(["-q", "/dev/null", "/usr/bin/true"])
            .status()
            .is_ok_and(|status| status.success())
        {
            return false;
        }

        let binary = env!("CARGO_BIN_EXE_agency-manager");
        let mut child = Command::new("script")
            .args(["-q", "/dev/null", binary])
            .env("HOME", &self.home)
            .env("AGENCY_MANAGER_ROOT", &self.root)
            .env("AGENCY_MANAGER_DEST", &self.dest)
            .env("AGENCY_MANAGER_AGENTS_DEST", &self.agents_dest)
            .env("AGENCY_MANAGER_PLUGINS_DEST", &self.plugins_dest)
            .env("AGENCY_MANAGER_CACHE_DIR", &self.cache)
            .env("AGENCY_MANAGER_STATE_DIR", &self.state)
            .env("XDG_CONFIG_HOME", self.dir.path().join("xdg-config"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn tui");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(keys)
            .expect("keys");

        let started = Instant::now();
        loop {
            if let Some(status) = child.try_wait().expect("wait") {
                assert!(status.success(), "tui exited with {status}");
                break;
            }
            if started.elapsed() > Duration::from_secs(20) {
                let _ = child.kill();
                panic!("tui did not exit after {keys:?}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }
}

#[test]
fn environment_variables_redirect_all_paths_and_keep_links() {
    let fixture = EnvFixture::new();
    fixture.init();

    assert!(fixture.root.join("agency.toml").is_file());
    assert!(fixture.dest.is_dir());
    assert!(fixture.agents_dest.is_dir());
    assert!(fixture.plugins_dest.is_dir());
    assert!(!fixture.home.join(".agents").exists());
    assert!(!fixture.home.join(".config").exists());
    assert!(!fixture.dir.path().join("xdg-config/opencode").exists());

    let names = ["alpha", "beta", "gamma", "delta", "epsilon"];
    for name in names {
        fixture.new_asset("skill", name);
    }
    fixture.new_asset("agent", "advice");
    fixture.new_asset("plugin", "timer");

    for name in names {
        assert!(fixture.dest.join(name).is_symlink(), "{name} is linked");
    }
    assert!(fixture.agents_dest.join("advice.md").is_symlink());
    assert!(fixture.plugins_dest.join("timer").is_symlink());

    // Relinking one asset must never take another asset's link away.
    for _ in 0..3 {
        fixture
            .command()
            .args(["uninstall", "alpha"])
            .assert()
            .success();
        assert!(!fixture.dest.join("alpha").exists());

        fixture
            .command()
            .args(["install", "alpha"])
            .assert()
            .success();
        for name in names {
            assert!(
                fixture.dest.join(name).is_symlink(),
                "{name} survived installing alpha"
            );
        }
    }

    // A full install prunes only stale links. A detected-but-unregistered
    // asset is not stale: its managed path still exists.
    let ghost = fixture.root.join("skills/authored/ghost");
    std::fs::create_dir_all(&ghost).expect("ghost");
    std::fs::write(
        ghost.join("SKILL.md"),
        "---\nname: ghost\ndescription: Unregistered.\n---\n",
    )
    .expect("ghost skill");
    std::os::unix::fs::symlink(&ghost, fixture.dest.join("ghost")).expect("ghost link");

    let dead = fixture
        .root
        .join("skills/authored/dead")
        .join("removed-elsewhere");
    std::os::unix::fs::symlink(&dead, fixture.dest.join("dead")).expect("dead link");

    fixture.command().arg("install").assert().success();
    assert!(fixture.dest.join("ghost").is_symlink());
    assert!(!fixture.dest.join("dead").exists());
    for name in names {
        assert!(fixture.dest.join(name).is_symlink());
    }
}

#[test]
fn init_does_not_prompt_in_a_non_tty_and_uses_the_environment_root() {
    let fixture = EnvFixture::new();
    fixture
        .command()
        .args(["init", "--no-git"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Managed directory").not())
        .stdout(predicate::str::contains(format!(
            "managed directory: {}",
            fixture.root.display()
        )));
    assert!(fixture.root.join("agency.toml").is_file());
}

#[test]
fn the_tui_uses_the_environment_paths_and_installs_one_asset() {
    let fixture = EnvFixture::new();
    fixture.init();
    for name in ["alpha", "beta", "gamma"] {
        fixture.new_asset("skill", name);
    }

    // No manage-agency entry yet, so the dashboard asks its setup question.
    // Declining writes the answer below AGENCY_MANAGER_STATE_DIR, proving the
    // state path is redirected too.
    if !fixture.tui(b"nq") {
        eprintln!("skipping the TUI assertions: `script` is not usable");
        return;
    }
    assert!(fixture.state.join("state.toml").is_file());
    assert!(!fixture.home.join(".agents").exists());

    // Answering the question removes it from later sessions.
    fixture.new_asset("skill", "manage-agency");
    fixture
        .command()
        .args(["uninstall", "alpha"])
        .assert()
        .success();
    assert!(!fixture.dest.join("alpha").exists());

    // The first row is alpha; `i` links it and leaves the others alone.
    fixture.tui(b"iq");
    for name in ["alpha", "beta", "gamma"] {
        assert!(
            fixture.dest.join(name).is_symlink(),
            "{name} is linked after pressing i"
        );
    }
}
