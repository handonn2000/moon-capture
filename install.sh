#!/bin/sh
# Installs MoonCapture, or updates it:
#
#   curl -fsSL https://raw.githubusercontent.com/handonn2000/moon-capture/main/install.sh | sh
#
# Downloads the disk image of the newest release, compares its SHA-256 with the one in the release
# and copies the app to /Applications, or to ~/Applications if you may not write there. Never uses
# sudo. Recordings, settings and speech models are not touched.
#
#   MOONCAPTURE_VERSION=0.1.0   installs this version
#   MOONCAPTURE_FOLDER=~/Tools  installs into this folder
#   MOONCAPTURE_SOURCE=URL      gets the files from here, for tests
#
# The app has this script inside and uses it, too. `install.sh newest` prints the newest version.
# `install.sh update` prepares everything while the app runs, says "ready", and waits for "go" and
# the end of the app.
set -eu

releases=https://github.com/handonn2000/moon-capture/releases

say() { printf '%s\n' "$*"; }

fail() {
    printf 'MoonCapture was not installed: %s\n' "$*" >&2
    exit 1
}

fetch() { curl -fsSL --retry 3 -o "$2" "$1" || fail "$1 cannot be downloaded."; }

clean_up() {
    if [ -d "$work/image" ]; then hdiutil detach -quiet "$work/image" || true; fi
    if [ -n "$new" ]; then rm -rf "$new"; fi
    rm -rf "$work"
    # Whatever has happened, whoever clicked "Update" gets the app back.
    if [ -n "$open_again" ]; then open "$app"; fi
}

check_mac() {
    [ "$(uname -s)" = Darwin ] || fail "it only runs on macOS."
    # A shell that runs under Rosetta calls the processor x86_64.
    [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ] ||
        fail "it needs a Mac with Apple Silicon."
    system=$(sw_vers -productVersion)
    major=${system%%.*}
    minor=${system#*.}
    [ "$minor" != "$system" ] || minor=0
    minor=${minor%%.*}
    if [ "$major" -lt 15 ] || { [ "$major" -eq 15 ] && [ "$minor" -lt 2 ]; }; then
        fail "it needs macOS 15.2 or newer, and this is macOS $system."
    fi
}

newest_version() {
    # This address leads to .../releases/tag/v0.1.0.
    page=$(curl -fsSL --retry 3 -o /dev/null -w '%{url_effective}' "$releases/latest") ||
        fail "there is no release at $releases."
    case $page in
        */tag/v*) say "${page##*/tag/v}" ;;
        *) fail "there is no release at $releases." ;;
    esac
}

# The app has started this script and reads what it says. Our input ends together with the app.
wait_for_app() {
    # Without the app nobody reads. That must not keep us from cleaning up.
    trap '' PIPE
    # If macOS does not let the app change programs, the user should know before the app ends.
    mkdir "$app/.update" || fail "macOS does not allow to replace it."
    rmdir "$app/.update"
    say ready
    exec >&2
    read -r answer && [ "$answer" = go ] || exit 0
    open_again=yes
    cat >/dev/null
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        pgrep -x MoonCapture >/dev/null || break
        sleep 1
    done
}

# Everything is in a function, so that nothing happens if the download of this script breaks off.
main() {
    task=${1:-install}
    check_mac
    version=${MOONCAPTURE_VERSION:-}
    [ -n "$version" ] || version=$(newest_version)
    if [ "$task" = newest ]; then
        say "$version"
        return
    fi
    source=${MOONCAPTURE_SOURCE:-$releases/download/v$version}
    folder=${MOONCAPTURE_FOLDER:-/Applications}
    if [ -z "${MOONCAPTURE_FOLDER:-}" ] && [ ! -w "$folder" ]; then folder=$HOME/Applications; fi
    app=$folder/MoonCapture.app

    new=
    open_again=
    work=$(mktemp -d)
    trap clean_up EXIT
    trap 'exit 1' HUP INT TERM

    image=MoonCapture-$version.dmg
    say "Downloading MoonCapture $version"
    fetch "$source/$image" "$work/$image"
    fetch "$source/$image.sha256" "$work/$image.sha256"
    (cd "$work" && shasum -a 256 -c "$image.sha256" >/dev/null) ||
        fail "the download is damaged. Please try again."

    mkdir "$work/image"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/image" "$work/$image" ||
        fail "the disk image cannot be opened."
    mkdir -p "$folder"
    new=$folder/.MoonCapture-$$.app
    ditto "$work/image/MoonCapture.app" "$new"
    codesign --verify --strict --deep "$new" || fail "the app is damaged."

    if [ "$task" = update ]; then wait_for_app; fi
    # It may be recording a meeting.
    if pgrep -x MoonCapture >/dev/null; then
        fail "it is running. Quit it with a right click on its icon, then try again."
    fi
    rm -rf "$app"
    mv "$new" "$app"
    new=
    say "Installed $app"
    if [ "$task" = install ] && [ -z "${MOONCAPTURE_SOURCE:-}" ]; then
        open "$app"
        say "MoonCapture is now in the menu bar."
    fi
}

main "$@"
