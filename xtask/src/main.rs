//! Builds the app: `cargo xtask bundle`, `cargo xtask dmg`, `cargo xtask icon`.
//!
//! Apart from Cargo, it only calls tools that come with macOS or with Xcode's command line tools.

mod licenses;

use std::{
    env,
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use clap::Parser;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const IDENTIFIER: &str = "io.github.handonn2000.mooncapture";
const HELPER: &str = "mooncapture-transcriber";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Builds MoonCapture on a Mac.
#[derive(Debug, Parser)]
#[command(name = "cargo xtask", bin_name = "cargo xtask")]
enum Task {
    /// Builds MoonCapture.app.
    Bundle(Options),
    /// Builds MoonCapture.app and packs it into a disk image.
    Dmg(Options),
    /// Compiles the icon after it was changed. Needs Xcode 26 or newer.
    Icon,
}

#[derive(Debug, clap::Args)]
struct Options {
    /// The certificate for the signature, such as "Developer ID Application: …".
    /// `security find-identity -v -p codesigning` lists yours. Without one, the app is signed for
    /// this Mac only.
    #[arg(long)]
    identity: Option<String>,
    /// Builds faster, but the app is slower.
    #[arg(long)]
    debug: bool,
    /// Builds an app that can take pictures of itself.
    #[arg(long)]
    tour: bool,
}

fn main() -> ExitCode {
    let task = Task::parse();
    let icon_only = matches!(task, Task::Icon);
    if !cfg!(target_os = "macos") || !(cfg!(target_arch = "aarch64") || icon_only) {
        eprintln!("The app can only be built on a Mac with Apple Silicon.");
        return ExitCode::FAILURE;
    }
    let result = match task {
        Task::Bundle(options) => bundle(&options),
        Task::Dmg(options) => dmg(&options),
        Task::Icon => icon(),
    };
    match result {
        Ok(path) => {
            println!("{}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Builds the programs and puts everything into a bundle.
fn bundle(options: &Options) -> Result<PathBuf> {
    let app = source("apps/mooncapture");
    let mut build = Command::new(env!("CARGO"));
    build.current_dir(source("")).args(["build", "--locked", "-p", "mooncapture", "-p", HELPER]);
    if !options.debug {
        build.arg("--release");
    }
    if options.tour {
        build.args(["--features", "mooncapture/tour"]);
    }
    run(&mut build)?;
    warn_about_old_sdk();

    let target = target()?;
    let programs = target.join(if options.debug { "debug" } else { "release" });
    let bundle = target.join("bundle/MoonCapture.app");
    remove(&bundle)?;
    let contents = bundle.join("Contents");
    let (macos, resources) = (contents.join("MacOS"), contents.join("Resources"));
    copy(&programs.join("mooncapture"), &macos.join("MoonCapture"))?;
    copy(&programs.join(HELPER), &macos.join(HELPER))?;
    let info = fs::read_to_string(app.join("bundle/Info.plist"))?;
    fs::write(contents.join("Info.plist"), info.replace("VERSION", VERSION))?;
    for file in ["Assets.car", "AppIcon.icns"] {
        copy(&app.join("icon").join(file), &resources.join(file))?;
    }
    for language in ["en.lproj", "vi.lproj"] {
        let file = Path::new(language).join("InfoPlist.strings");
        copy(&app.join("bundle").join(&file), &resources.join(&file))?;
    }
    copy(&source("LICENSE"), &resources.join("LICENSE"))?;
    copy(&source("THIRD_PARTY_NOTICES.md"), &resources.join("THIRD_PARTY_NOTICES.md"))?;
    fs::write(resources.join("LICENSES.txt"), licenses::collect(&["mooncapture", HELPER])?)?;

    // From the inside out, because the outer signature covers the inner ones.
    sign(&macos.join(HELPER), &format!("{IDENTIFIER}.transcriber"), None, options)?;
    sign(&bundle, IDENTIFIER, Some(&app.join("bundle/entitlements.plist")), options)?;
    run(Command::new("codesign").args(["--verify", "--strict", "--deep"]).arg(&bundle))?;
    Ok(bundle)
}

/// Signs a program or a bundle, with the protection that Apple asks for before it notarises.
fn sign(path: &Path, identifier: &str, entitlements: Option<&Path>, options: &Options) -> Result {
    let mut sign = Command::new("codesign");
    sign.args(["--force", "--options", "runtime", "--identifier", identifier]);
    match &options.identity {
        Some(identity) => sign.args(["--timestamp", "--sign", identity]),
        // macOS remembers permissions for whoever fulfils this requirement. The usual one of a
        // signature without a certificate is the hash of the program, so that the user would be
        // asked again after every build.
        None => sign
            .args(["--timestamp=none", "--sign", "-", "--requirements"])
            .arg(format!("=designated => identifier \"{identifier}\"")),
    };
    if let Some(entitlements) = entitlements {
        sign.arg("--entitlements").arg(entitlements);
    }
    run(sign.arg(path))
}

/// Packs the app into a disk image with a link to the folder for programs.
fn dmg(options: &Options) -> Result<PathBuf> {
    let bundle = bundle(options)?;
    let folder = bundle.with_file_name("dmg");
    remove(&folder)?;
    fs::create_dir_all(&folder)?;
    run(Command::new("ditto").arg(&bundle).arg(folder.join("MoonCapture.app")))?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", folder.join("Applications"))?;
    let image = bundle.with_file_name(format!("MoonCapture-{VERSION}.dmg"));
    run(Command::new("hdiutil")
        .args(["create", "-quiet", "-ov", "-format", "ULFO", "-fs", "APFS"])
        .args(["-volname", "MoonCapture", "-srcfolder"])
        .args([&folder, &image]))?;
    if let Some(identity) = &options.identity {
        run(Command::new("codesign").args(["--timestamp", "--sign", identity]).arg(&image))?;
    }
    Ok(image)
}

/// Compiles the layers of the icon for macOS 26 and newer, and a flat icon for older versions.
/// The results are part of the repository, so that nobody needs Xcode to build the app.
fn icon() -> Result<PathBuf> {
    let folder = source("apps/mooncapture/icon");
    let output = target()?.join("icon");
    remove(&output)?;
    fs::create_dir_all(&output)?;
    run(Command::new("xcrun")
        .arg("actool")
        .arg(folder.join("AppIcon.icon"))
        .args(["--app-icon", "AppIcon", "--platform", "macosx", "--target-device", "mac"])
        .args(["--minimum-deployment-target", "15.2", "--development-region", "en"])
        .args(["--errors", "--warnings", "--output-format", "human-readable-text"])
        .arg("--output-partial-info-plist")
        .arg(output.join("Info.plist"))
        .arg("--compile")
        .arg(&output))?;
    for file in ["Assets.car", "AppIcon.icns"] {
        copy(&output.join(file), &folder.join(file))?;
    }
    Ok(folder)
}

/// macOS gives the look of a version only to programs that were built with its SDK.
fn warn_about_old_sdk() {
    let version = Command::new("xcrun").args(["--sdk", "macosx", "--show-sdk-version"]).output();
    let version = version.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let major = version.ok().and_then(|version| version.split('.').next()?.trim().parse().ok());
    if major.is_some_and(|major: u32| major < 26) {
        eprintln!("The SDK is older than macOS 26, so the app will not have Liquid Glass.");
    }
}

/// A path in the repository.
fn source(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}

/// The folder into which Cargo builds. This program is in `debug` there.
fn target() -> Result<PathBuf> {
    let program = env::current_exe()?;
    Ok(program.ancestors().nth(2).ok_or("cargo has another layout now")?.to_owned())
}

/// Copies a file and makes the folder for it.
fn copy(from: &Path, to: &Path) -> Result {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::copy(from, to).map_err(|error| format!("{}: {error}", from.display()))?;
    Ok(())
}

/// Removes a folder that an earlier run has left.
fn remove(folder: &Path) -> Result {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Runs a command and shows what it prints.
fn run(command: &mut Command) -> Result {
    let status = command
        .status()
        .map_err(|error| format!("{}: {error}", command.get_program().display()))?;
    if status.success() { Ok(()) } else { Err(format!("{command:?} failed").into()) }
}
