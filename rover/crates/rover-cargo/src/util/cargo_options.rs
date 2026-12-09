//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/CargoOptions.kt

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CargoOption {
    pub name: &'static str,
    pub description: &'static str,
}

impl CargoOption {
    pub fn long_name(&self) -> String {
        format!("--{}", self.name)
    }
}

const fn option(name: &'static str, description: &'static str) -> CargoOption {
    CargoOption { name, description }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CargoCommands {
    Bench,
    Build,
    Check,
    Clean,
    Doc,
    Fetch,
    Fix,
    Run,
    Rustc,
    Rustdoc,
    Test,
    GenerateLockfile,
    LocateProject,
    Metadata,
    Pkgid,
    Tree,
    Update,
    Vendor,
    VerifyProject,
    Init,
    Install,
    New,
    Search,
    Uninstall,
    Login,
    Owner,
    Package,
    Publish,
    Yank,
    Help,
    Version,
}

impl CargoCommands {
    pub const ALL: [CargoCommands; 31] = [
        CargoCommands::Bench,
        CargoCommands::Build,
        CargoCommands::Check,
        CargoCommands::Clean,
        CargoCommands::Doc,
        CargoCommands::Fetch,
        CargoCommands::Fix,
        CargoCommands::Run,
        CargoCommands::Rustc,
        CargoCommands::Rustdoc,
        CargoCommands::Test,
        CargoCommands::GenerateLockfile,
        CargoCommands::LocateProject,
        CargoCommands::Metadata,
        CargoCommands::Pkgid,
        CargoCommands::Tree,
        CargoCommands::Update,
        CargoCommands::Vendor,
        CargoCommands::VerifyProject,
        CargoCommands::Init,
        CargoCommands::Install,
        CargoCommands::New,
        CargoCommands::Search,
        CargoCommands::Uninstall,
        CargoCommands::Login,
        CargoCommands::Owner,
        CargoCommands::Package,
        CargoCommands::Publish,
        CargoCommands::Yank,
        CargoCommands::Help,
        CargoCommands::Version,
    ];

    pub fn description(self) -> &'static str {
        match self {
            CargoCommands::Bench => "Execute benchmarks of a package",
            CargoCommands::Build => "Compile the current package",
            CargoCommands::Check => "Check the current package",
            CargoCommands::Clean => "Remove generated artifacts",
            CargoCommands::Doc => "Build a package's documentation",
            CargoCommands::Fetch => "Fetch dependencies of a package from the network",
            CargoCommands::Fix => "Automatically fix lint warnings reported by rustc",
            CargoCommands::Run => "Run the current package",
            CargoCommands::Rustc => {
                "Compile the current package, and pass extra options to the compiler"
            }
            CargoCommands::Rustdoc => {
                "Build a package's documentation, using specified custom flags"
            }
            CargoCommands::Test => "Execute unit and integration tests of a package",
            CargoCommands::GenerateLockfile => "Generate the lockfile for a package",
            CargoCommands::LocateProject => {
                "Print a JSON representation of a Cargo.toml file's location"
            }
            CargoCommands::Metadata => "Machine-readable metadata about the current package",
            CargoCommands::Pkgid => "Print a fully qualified package specification",
            CargoCommands::Tree => "Display a tree visualization of a dependency graph",
            CargoCommands::Update => "Update dependencies as recorded in the local lock file",
            CargoCommands::Vendor => "Vendor all dependencies locally",
            CargoCommands::VerifyProject => "Check correctness of crate manifest",
            CargoCommands::Init => "Create a new Cargo package in an existing directory",
            CargoCommands::Install => "Build and install a Rust binary",
            CargoCommands::New => "Create a new Cargo package",
            CargoCommands::Search => "Search packages in crates.io",
            CargoCommands::Uninstall => "Remove a Rust binary",
            CargoCommands::Login => "Save an API token from the registry locally",
            CargoCommands::Owner => "Manage the owners of a crate on the registry",
            CargoCommands::Package => "Assemble the local package into a distributable tarball",
            CargoCommands::Publish => "Upload a package to the registry",
            CargoCommands::Yank => "Remove a pushed crate from the index",
            CargoCommands::Help => "Get help for a Cargo command",
            CargoCommands::Version => "Show version information",
        }
    }

    pub fn options(self) -> &'static [CargoOption] {
        match self {
            CargoCommands::Bench => {
                const {
                    &[
                        option("no-run", "Compile, but don’t run benchmarks"),
                        option("no-fail-fast", "Run all benchmarks regardless of failure"),
                        option("package", "Benchmark only the specified packages"),
                        option("workspace", "Benchmark all members in the workspace"),
                        option("all", "Deprecated alias for --workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("lib", "Benchmark the package’s library"),
                        option("bin", "Benchmark the specified binary"),
                        option("bins", "Benchmark all binary targets"),
                        option("example", "Benchmark the specified example"),
                        option("examples", "Benchmark all example targets"),
                        option("test", "Benchmark the specified integration test"),
                        option(
                            "tests",
                            "Benchmark all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Benchmark the specified benchmark"),
                        option(
                            "benches",
                            "Benchmark all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Benchmark all targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Benchmark for the given architecture"),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Build => {
                const {
                    &[
                        option("package", "Build only the specified packages"),
                        option("workspace", "Build all members in the workspace"),
                        option("all", "Deprecated alias for --workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("lib", "Build the package’s library"),
                        option("bin", "Build the specified binary"),
                        option("bins", "Build all binary targets"),
                        option("example", "Build the specified example"),
                        option("examples", "Build all example targets"),
                        option("test", "Build the specified integration test"),
                        option(
                            "tests",
                            "Build all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Build the specified benchmark"),
                        option(
                            "benches",
                            "Build all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Build all targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Build for the given architecture"),
                        option(
                            "release",
                            "Build optimized artifacts with the release profile",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("out-dir", "Copy final artifacts to this directory"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option(
                            "build-plan",
                            "Outputs a series of JSON messages to stdout that indicate the commands to run the build",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Check => {
                const {
                    &[
                        option("package", "Check only the specified packages"),
                        option("workspace", "Check all members in the workspace"),
                        option("all", "Deprecated alias for --workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("lib", "Check the package’s library"),
                        option("bin", "Check the specified binary"),
                        option("bins", "Check all binary targets"),
                        option("example", "Check the specified example"),
                        option("examples", "Check all example targets"),
                        option("test", "Check the specified integration test"),
                        option(
                            "tests",
                            "Check all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Check the specified benchmark"),
                        option(
                            "benches",
                            "Check all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Check all targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Check for the given architecture"),
                        option(
                            "release",
                            "Check optimized artifacts with the release profile",
                        ),
                        option("profile", "Changes check behavior"),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Clean => {
                const {
                    &[
                        option("package", "Clean only the specified packages"),
                        option(
                            "doc",
                            "This option will cause cargo clean to remove only the doc directory in the target directory",
                        ),
                        option(
                            "release",
                            "Clean all artifacts that were built with the release or bench profiles",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("target", "Clean for the given architecture"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Doc => {
                const {
                    &[
                        option("open", "Open the docs in a browser after building them"),
                        option("no-deps", "Do not build documentation for dependencies"),
                        option(
                            "document-private-items",
                            "Include non-public items in the documentation",
                        ),
                        option("package", "Document only the specified packages"),
                        option("workspace", "Document all members in the workspace"),
                        option("all", "Deprecated alias for --workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("lib", "Document the package’s library"),
                        option("bin", "Document the specified binary"),
                        option("bins", "Document all binary targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Document for the given architecture"),
                        option(
                            "release",
                            "Document optimized artifacts with the release profile",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Fetch => {
                const {
                    &[
                        option("target", "Fetch for the given architecture"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Fix => {
                const {
                    &[
                        option(
                            "broken-code",
                            "Fix code even if it already has compiler errors",
                        ),
                        option(
                            "edition",
                            "Apply changes that will update the code to the latest edition",
                        ),
                        option(
                            "edition-idioms",
                            "Apply suggestions that will update code to the preferred style for the current edition",
                        ),
                        option("allow-no-vcs", "Fix code even if a VCS was not detected"),
                        option(
                            "allow-dirty",
                            "Fix code even if the working directory has changes",
                        ),
                        option(
                            "allow-staged",
                            "Fix code even if the working directory has staged changes",
                        ),
                        option("package", "Fix only the specified packages"),
                        option("workspace", "Fix all members in the workspace"),
                        option("all", "Deprecated alias for --workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("lib", "Fix the package’s library"),
                        option("bin", "Fix the specified binary"),
                        option("bins", "Fix all binary targets"),
                        option("example", "Fix the specified example"),
                        option("examples", "Fix all example targets"),
                        option("test", "Fix the specified integration test"),
                        option(
                            "tests",
                            "Fix all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Fix the specified benchmark"),
                        option(
                            "benches",
                            "Fix all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Fix all targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Fix for the given architecture"),
                        option(
                            "release",
                            "Fix optimized artifacts with the release profile",
                        ),
                        option("profile", "Changes fix behavior"),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Run => {
                const {
                    &[
                        option("package", "The package to run"),
                        option("bin", "Run the specified binary"),
                        option("example", "Run the specified example"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Run for the given architecture"),
                        option(
                            "release",
                            "Run optimized artifacts with the release profile",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Rustc => {
                const {
                    &[
                        option("package", "The package to build"),
                        option("lib", "Build the package’s library"),
                        option("bin", "Build the specified binary"),
                        option("bins", "Build all binary targets"),
                        option("example", "Build the specified example"),
                        option("examples", "Build all example targets"),
                        option("test", "Build the specified integration test"),
                        option(
                            "tests",
                            "Build all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Build the specified benchmark"),
                        option(
                            "benches",
                            "Build all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Build all targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Build for the given architecture"),
                        option(
                            "release",
                            "Build optimized artifacts with the release profile",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Rustdoc => {
                const {
                    &[
                        option("open", "Open the docs in a browser after building them"),
                        option("package", "The package to document"),
                        option("lib", "Document the package’s library"),
                        option("bin", "Document the specified binary"),
                        option("bins", "Document all binary targets"),
                        option("example", "Document the specified example"),
                        option("examples", "Document all example targets"),
                        option("test", "Document the specified integration test"),
                        option(
                            "tests",
                            "Document all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Document the specified benchmark"),
                        option(
                            "benches",
                            "Document all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Document all targets"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Document for the given architecture"),
                        option(
                            "release",
                            "Document optimized artifacts with the release profile",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::Test => {
                const {
                    &[
                        option("no-run", "Compile, but don’t run tests"),
                        option("no-fail-fast", "Run all tests regardless of failure"),
                        option("package", "Test only the specified packages"),
                        option("workspace", "Test all members in the workspace"),
                        option("all", "Deprecated alias for --workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("lib", "Test the package’s library"),
                        option("bin", "Test the specified binary"),
                        option("bins", "Test all binary targets"),
                        option("example", "Test the specified example"),
                        option("examples", "Test all example targets"),
                        option("test", "Test the specified integration test"),
                        option(
                            "tests",
                            "Test all targets in test mode that have the test = true manifest flag set",
                        ),
                        option("bench", "Test the specified benchmark"),
                        option(
                            "benches",
                            "Test all targets in benchmark mode that have the bench = true manifest flag set",
                        ),
                        option("all-targets", "Test all targets"),
                        option("doc", "Test only the library’s documentation"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Test for the given architecture"),
                        option(
                            "release",
                            "Test optimized artifacts with the release profile",
                        ),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option(
                            "message-format",
                            "The output format for diagnostic messages",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                        option("jobs", "Number of parallel jobs to run"),
                    ]
                }
            }
            CargoCommands::GenerateLockfile => {
                const {
                    &[
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::LocateProject => {
                const {
                    &[
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Metadata => {
                const {
                    &[
                        option(
                            "no-deps",
                            "Output information only about the workspace members and don’t fetch dependencies",
                        ),
                        option(
                            "format-version",
                            "Specify the version of the output format to use",
                        ),
                        option(
                            "filter-platform",
                            "This filters the resolve output to only include dependencies for the given target triple",
                        ),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Pkgid => {
                const {
                    &[
                        option(
                            "package",
                            "Get the package ID for the given package instead of the current package",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Tree => {
                const {
                    &[
                        option(
                            "invert",
                            "Show the reverse dependencies for the given package",
                        ),
                        option("no-dedupe", "Do not de-duplicate repeated dependencies"),
                        option(
                            "duplicates",
                            "Show only dependencies which come in multiple versions (implies --invert)",
                        ),
                        option("edges", "The dependency kinds to display"),
                        option(
                            "target",
                            "Filter dependencies matching the given target-triple",
                        ),
                        option("charset", "Chooses the character set to use for the tree"),
                        option("format", "Set the format string for each package"),
                        option("prefix", "Sets how each line is displayed"),
                        option("package", "Display only the specified packages"),
                        option("workspace", "Display all members in the workspace"),
                        option("exclude", "Exclude the specified packages"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                    ]
                }
            }
            CargoCommands::Update => {
                const {
                    &[
                        option("package", "Update only the specified packages"),
                        option(
                            "aggressive",
                            "When used with -p, dependencies of SPEC are forced to update as well",
                        ),
                        option(
                            "precise",
                            "When used with -p, allows you to specify a specific version number to set the package to",
                        ),
                        option(
                            "dry-run",
                            "Displays what would be updated, but doesn’t actually write the lockfile",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Vendor => {
                const {
                    &[
                        option(
                            "sync",
                            "Specify extra Cargo.toml manifests to workspaces which should also be vendored and synced to the output",
                        ),
                        option(
                            "no-delete",
                            "Don’t delete the \"vendor\" directory when vendoring, but rather keep all existing contents of the vendor directory",
                        ),
                        option(
                            "respect-source-config",
                            "Instead of ignoring [source] configuration by default in .cargo/config.toml read it and use it when downloading crates from crates.io, for example",
                        ),
                        option(
                            "versioned-dirs",
                            "Normally versions are only added to disambiguate multiple versions of the same package",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                    ]
                }
            }
            CargoCommands::VerifyProject => {
                const {
                    &[
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Init => {
                const {
                    &[
                        option("bin", "Create a package with a binary target (src/main.rs)"),
                        option("lib", "Create a package with a library target (src/lib.rs)"),
                        option("edition", "Specify the Rust edition to use"),
                        option("name", "Set the package name"),
                        option(
                            "vcs",
                            "Initialize a new VCS repository for the given version control system (git, hg, pijul, or fossil) or do not initialize any version control at all (none)",
                        ),
                        option(
                            "registry",
                            "This sets the publish field in Cargo.toml to the given registry name which will restrict publishing only to that registry",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Install => {
                const {
                    &[
                        option("vers", "Specify a version to install"),
                        option("version", "Specify a version to install"),
                        option("git", "Git URL to install the specified crate from"),
                        option("branch", "Branch to use when installing from git"),
                        option("tag", "Tag to use when installing from git"),
                        option("rev", "Specific commit to use when installing from git"),
                        option("path", "Filesystem path to local crate to install"),
                        option("list", "List all installed packages and their versions"),
                        option("force", "Force overwriting existing crates or binaries"),
                        option(
                            "no-track",
                            "By default, Cargo keeps track of the installed packages with a metadata file stored in the installation root directory",
                        ),
                        option("bin", "Install only the specified binary"),
                        option("bins", "Install all binaries"),
                        option("example", "Install only the specified example"),
                        option("examples", "Install all examples"),
                        option("root", "Directory to install packages into"),
                        option("registry", "Name of the registry to use"),
                        option("index", "The URL of the registry index to use"),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("target", "Install for the given architecture"),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option(
                            "debug",
                            "Build with the dev profile instead the release profile",
                        ),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("jobs", "Number of parallel jobs to run"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::New => {
                const {
                    &[
                        option("bin", "Create a package with a binary target (src/main.rs)"),
                        option("lib", "Create a package with a library target (src/lib.rs)"),
                        option("edition", "Specify the Rust edition to use"),
                        option("name", "Set the package name"),
                        option(
                            "vcs",
                            "Initialize a new VCS repository for the given version control system (git, hg, pijul, or fossil) or do not initialize any version control at all (none)",
                        ),
                        option(
                            "registry",
                            "This sets the publish field in Cargo.toml to the given registry name which will restrict publishing only to that registry",
                        ),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Search => {
                const {
                    &[
                        option(
                            "limit",
                            "Limit the number of results (default: 10, max: 100)",
                        ),
                        option("index", "The URL of the registry index to use"),
                        option("registry", "Name of the registry to use"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Uninstall => {
                const {
                    &[
                        option("package", "Package to uninstall"),
                        option("bin", "Only uninstall the binary NAME"),
                        option("root", "Directory to uninstall packages from"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Login => {
                const {
                    &[
                        option("registry", "Name of the registry to use"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Owner => {
                const {
                    &[
                        option("add", "Invite the given user or team as an owner"),
                        option("remove", "Remove the given user or team as an owner"),
                        option("list", "List owners of a crate"),
                        option("token", "API token to use when authenticating"),
                        option("index", "The URL of the registry index to use"),
                        option("registry", "Name of the registry to use"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Package => {
                const {
                    &[
                        option(
                            "list",
                            "Print files included in a package without making one",
                        ),
                        option("no-verify", "Don’t verify the contents by building them"),
                        option(
                            "no-metadata",
                            "Ignore warnings about a lack of human-usable metadata (such as the description or the license)",
                        ),
                        option(
                            "allow-dirty",
                            "Allow working directories with uncommitted VCS changes to be packaged",
                        ),
                        option("target", "Package for the given architecture"),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("jobs", "Number of parallel jobs to run"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Publish => {
                const {
                    &[
                        option("dry-run", "Perform all checks without uploading"),
                        option("token", "API token to use when authenticating"),
                        option("no-verify", "Don’t verify the contents by building them"),
                        option(
                            "allow-dirty",
                            "Allow working directories with uncommitted VCS changes to be packaged",
                        ),
                        option("index", "The URL of the registry index to use"),
                        option("registry", "Name of the registry to use"),
                        option("target", "Publish for the given architecture"),
                        option(
                            "target-dir",
                            "Directory for all generated artifacts and intermediate files",
                        ),
                        option(
                            "features",
                            "Space or comma separated list of features to activate",
                        ),
                        option(
                            "all-features",
                            "Activate all available features of all selected packages",
                        ),
                        option(
                            "no-default-features",
                            "Do not activate the default feature of the current directory’s package",
                        ),
                        option("manifest-path", "Path to the Cargo.toml file"),
                        option(
                            "frozen",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "locked",
                            "Either of these flags requires that the Cargo.lock file is up-to-date",
                        ),
                        option(
                            "offline",
                            "Prevents Cargo from accessing the network for any reason",
                        ),
                        option("jobs", "Number of parallel jobs to run"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Yank => {
                const {
                    &[
                        option("vers", "The version to yank or un-yank"),
                        option("undo", "Undo a yank, putting a version back into the index"),
                        option("token", "API token to use when authenticating"),
                        option("index", "The URL of the registry index to use"),
                        option("registry", "Name of the registry to use"),
                        option("verbose", "Use verbose output"),
                        option("quiet", "No output printed to stdout"),
                        option("color", "Control when colored output is used"),
                        option("help", "Prints help information"),
                    ]
                }
            }
            CargoCommands::Help => &[],
            CargoCommands::Version => {
                const { &[option("verbose", "Display additional version information")] }
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CargoCommands::Bench => "BENCH",
            CargoCommands::Build => "BUILD",
            CargoCommands::Check => "CHECK",
            CargoCommands::Clean => "CLEAN",
            CargoCommands::Doc => "DOC",
            CargoCommands::Fetch => "FETCH",
            CargoCommands::Fix => "FIX",
            CargoCommands::Run => "RUN",
            CargoCommands::Rustc => "RUSTC",
            CargoCommands::Rustdoc => "RUSTDOC",
            CargoCommands::Test => "TEST",
            CargoCommands::GenerateLockfile => "GENERATE_LOCKFILE",
            CargoCommands::LocateProject => "LOCATE_PROJECT",
            CargoCommands::Metadata => "METADATA",
            CargoCommands::Pkgid => "PKGID",
            CargoCommands::Tree => "TREE",
            CargoCommands::Update => "UPDATE",
            CargoCommands::Vendor => "VENDOR",
            CargoCommands::VerifyProject => "VERIFY_PROJECT",
            CargoCommands::Init => "INIT",
            CargoCommands::Install => "INSTALL",
            CargoCommands::New => "NEW",
            CargoCommands::Search => "SEARCH",
            CargoCommands::Uninstall => "UNINSTALL",
            CargoCommands::Login => "LOGIN",
            CargoCommands::Owner => "OWNER",
            CargoCommands::Package => "PACKAGE",
            CargoCommands::Publish => "PUBLISH",
            CargoCommands::Yank => "YANK",
            CargoCommands::Help => "HELP",
            CargoCommands::Version => "VERSION",
        }
    }

    pub fn presentable_name(self) -> String {
        self.name().to_lowercase().replace('_', "-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(CargoCommands::Build.presentable_name(), "build");
        assert_eq!(
            CargoCommands::GenerateLockfile.presentable_name(),
            "generate-lockfile"
        );
        assert_eq!(CargoCommands::Help.options(), &[]);
        let verbose = CargoCommands::Version.options()[0];
        assert_eq!(verbose.long_name(), "--verbose");
        assert_eq!(
            verbose.description,
            "Display additional version information"
        );
        assert!(
            CargoCommands::ALL
                .iter()
                .all(|it| !it.description().is_empty())
        );
    }
}
