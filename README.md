# WinRust Minimal

A compact build of the WinRust folder manager for Windows 11 x64. Based on
[HuhDept/WinRust](https://github.com/HuhDept/WinRust). This is an independent
build of the file manager, with its own update channel.

The default view uses small icons, compact spacing and filenames for both
old and new folders. The status bar and the eight file-operation buttons are
hidden. The address bar takes the space that the buttons used to occupy.
Keyboard commands and context menus remain available.

## Updates

The release workflow checks for stable WinRust versions every four hours.
It resolves a published tag, checks out the corresponding commit, applies
the Minimal changes, runs the Windows UI checks and prepares a release.
The publishing job runs separately from the read-only build job.
If several stable versions arrive between checks, the newest one gets priority.
Later checks look for missing stable versions among the 30 most recent upstream
releases, starting at v0.8.9, and fill one gap at a time. This also covers
computers that installed an intermediate release. A failed build never replaces
the working copy on a computer.

The updater is part of the Windows file manager. It reads the local WinRust
version and plugin markers, then checks for a matching public release when
a newer WinRust has finished installing. It checks the repository owner,
workflow, build result, upstream tag, release digest and executable format.
No GitHub account or command-line client is needed on the computer.

Press **Ctrl+Shift+F12** in an installed Minimal folder window for update
settings or rollback. The standalone EXE in Releases is the payload for
the updater. It does not configure Windows folder associations by itself.

## Source

The upstream project supplies the folder manager and its MIT license.
The repository contains only the Minimal changes, checks and release
automation. The project is unaffiliated with the original WinRust team.
