# GpuiSVN user guide

English | [简体中文](user-guide.zh-CN.md)

This guide describes every page of the native GPUI client. For a shorter walkthrough, see the [quick start](../QUICKSTART.md).

Applies to the current source. Updated: 2026-11-26.

## Contents

- [Getting started](#getting-started)
- [Interface overview](#interface-overview)
- [Workspaces](#workspaces)
- [File status](#file-status)
- [Commit](#commit)
- [Update](#update)
- [Diffs](#diffs)
- [Conflicts](#conflicts)
- [Stashes](#stashes)
- [Branching and merging](#branching-and-merging)
- [Properties](#properties)
- [Log and blame](#log-and-blame)
- [Settings](#settings)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Troubleshooting](#troubleshooting)
- [Feature boundaries](#feature-boundaries)

## Getting started

### Install SVN

GpuiSVN does not bundle SVN. Install the SVN CLI with your package manager, then open Settings → SVN executable to confirm the detected version and path. A custom executable can be entered manually; Detect searches again.

The status bar shows the active source (System or Custom path) and its version.

### Open a working copy

Select Add local copy at the bottom of the sidebar, or Open working copy on the welcome screen, and choose the folder that contains `.svn`. The application scans its status and lists changed entries. A folder without `.svn` is not a working copy.

The sidebar keeps the workspaces you have opened. Selecting an entry switches to it; the last workspace is reopened on the next launch.

### Check out a repository

Select Add remote copy to open Checkout. Enter the repository URL and a local folder that does not exist or is empty, then select Check out. The new working copy opens automatically when checkout finishes.

## Interface overview

- **Toolbar (also the window title bar):** page navigation (Workspace, Log, Properties, Update, Commit, Stash, Blame), Refresh, open in file manager, open in the configured editor, terminal, the Branch / Tag, Switch to branch, Merge and Cleanup group, the Migrate to Git entry, theme toggle, language toggle, and Settings. Opening a file uses the system text editor (Notepad on Windows, TextEdit on macOS) unless a developer editor is configured. The whole row is drawn by the app: drag an empty area to move the window, double-click to zoom it per system preference; the macOS traffic lights sit inside the left end of the toolbar, and Windows and Linux get app-drawn minimize, maximize and close buttons at the right end (on Linux this requires client-side decorations, otherwise the window manager keeps drawing its own title bar).
- **Sidebar:** opened workspaces with the current one highlighted, plus Add local copy and Add remote copy.
- **Header:** repository name and current page, the active revision, progress text while an operation runs, and any error with a dismiss button.
- **Content:** the selected page.
- **Status bar:** workspace path, the latest notice, the number of changed files, and the SVN source and version.

## Workspaces

Refreshing re-reads local status; it does not contact the repository. Update is the action that retrieves remote changes. Switching workspaces keeps each one's working-copy path in the sidebar.

Operations that are already running disable their buttons and show progress in the header. Authentication prompts appear as an overlay and can be cancelled.

## File status

The Workspace page groups entries by status. Badges show counts for Changed, Unversioned, Conflicted, and Missing, plus All; the selected badge filters the list. The search box matches paths.

| Status | Meaning | Actions |
| --- | --- | --- |
| Changed M | Local modification to a versioned file | View diff, stash, revert |
| Added A | Scheduled for version control | View diff, revert the schedule |
| Deleted D | Scheduled for versioned deletion | View diff, revert the schedule |
| Replaced R | An entry is replaced by a new one | View diff, revert the schedule |
| Unversioned ? | Not under version control | Add to version control, delete, stash unversioned |
| Conflicted C | Text, property, or tree conflict | Resolve |
| Missing ! | Versioned entry absent from disk | Revert, or schedule deletion |

Revert changes discards uncommitted local changes for that path. Delete unversioned file removes the local file or directory without using the recycle bin. Only the selected path is affected.

## Commit

The Commit page lists files with a scheduled change, including property-only changes. Unversioned files are not listed until they are added from the workspace.

1. Tick files individually, or use Select all and Clear.
2. Use the search box to narrow the list; hidden files remain selected.
3. Enter a commit message. It is required.
4. Select Commit and wait. The final SVN output, such as the committed revision, appears in the status bar, and the workspace refreshes.

Only selected paths are committed. Unselected changes stay local.

## Update

Open Update to compare the working copy with the repository.

- **Check** runs a remote status query and lists incoming revisions, requesting up to 200 entries.
- Selecting an incoming file previews that change first, including an image preview of the incoming revision.
- **Update now** runs the update. The Update result lists the changed files, and the workspace refreshes.
- If conflicts appear, resolve them before committing.

A failed check leaves update availability unknown; retry before assuming the working copy is current.

## Diffs

Selecting a workspace file loads its diff on the right. The header shows the compared revisions, for example `r120 → r121`, and offers Stash file and Open file. Conflicted files show the conflict editor instead.

Text files get a line-by-line diff rendered in the diff view, which toggles between inline and split layouts, highlights code by file extension, and scrolls long lines horizontally. Image files (PNG, JPEG, GIF, WebP, BMP, ICO, SVG, AVIF) render the working-copy picture instead of a diff, and an image that cannot be decoded points to **Open with**. Directories and other binary content state that no text diff is available.

The Log and Update pages reuse the same preview, taking file content from the revision being viewed rather than from disk. A deleted path cannot be read at its own revision, so the preview falls back to the previous revision; when neither revision resolves, the file is reported as unsupported.

Images render one revision at a time; there is no in-app side-by-side picture view or pixel-difference report. On the Log and Update pages, the **Compare** action sends both revisions to the configured diff tool, exporting the raw bytes of each so image content is not corrupted.

## Conflicts

A conflict means SVN could not reconcile local and repository changes. The editor adapts to the conflict type.

- **Text:** choose Local or Repository for each block, take the whole local or repository version, or select Edit here to write the merged result. The merged preview follows the current choices.
- **Property:** choose the local or repository value for each property, or edit it manually.
- **Tree:** file edit/delete conflicts offer a working or delete choice. Other tree conflicts are confirmed after handling them in another tool.
- **Raw:** content that cannot be split shows the original conflict information.

Select Apply to write the result and mark the conflict resolved locally. The result is not committed; review the diff and commit it separately.

## Stashes

Stashes are stored in local application data, keyed by workspace path. They are not SVN shelves and are not shared with the team.

- **Stash file** saves the selected file's local change as a patch and removes it from the working copy.
- **Stash unversioned** snapshots a selected unversioned file or directory, including binary files and empty directories, and removes it from the working copy.

The Stash page lists Working copy stashes and Unversioned snapshots separately. Apply restores the content; Delete stash or Delete snapshot removes the record. Records use fixed labels, and only whole files are stashed.

## Branching and merging

The toolbar offers Branch / Tag…, Switch to branch… and Merge…, each opening as a dialog overlay instead of a dedicated page. The migration icon, in its own group to the right of Cleanup, opens the SVN→Git wizard.

- **Create branch / tag**: enter a name (it must not contain `/`, `\`, `@` or whitespace); the target preview line shows the `branches/` or `tags/` path that will be created. The source revision may stay empty for HEAD, and a log message is required. When creating a branch you can tick "Switch working copy to the new branch"; the switch then lists the changed files.
- **Switch**: enter the target branch URL (an absolute local path also works for file:// repositories), or use "Pick branch…" for the standard repository layout or "Browse…" to walk the repository tree and select a folder; svn switch then runs and lists the changed files.
- **Merge**: "All eligible from branch" derives unmerged revision ranges from the source's `svn:mergeinfo` and merge history; "Range of revisions" takes explicit start and end revisions. Always run Preview (dry-run) first to see which files would change, then Apply. Merge results stay uncommitted in the working copy; resolve any conflicts on the Conflicts page before committing.

Deleting branches or tags (`svn rm` on a URL) still requires the command line or another client.

## Properties

The Properties page shows a project tree and a recursive search box. Selecting a file or directory displays:

- revision, schedule, size, and link target
- the current SVN properties, including binary values

To change properties, enter a name and value and select Save property; Delete by name removes the selected property. Changes are local until committed.

## Log and blame

The Log page queries the current workspace's history. Enter a keyword and select Search. The number of loaded revisions is set in Settings → Log. Selecting a revision shows its message and changed paths.

The Blame page accepts a workspace-relative path and lists the revision, author, and text of each line. It requires the path to exist in the working copy.

## Settings

- **Appearance:** Light or Dark theme, and Simplified Chinese or English interface.
- **Open with:** the system text editor (Notepad on Windows, TextEdit on macOS), VS Code, Cursor, Sublime Text, Zed, IntelliJ IDEA, or a custom command. The file path is appended to the command; an unavailable editor falls back to the system default and the settings page shows a warning.
- **External compare:** **Built-in only**, Beyond Compare, or a custom executable path. KDiff3, Meld, WinMerge, and P4Merge are listed but stay disabled until they are verified. When a tool is selected and detected, the diff headers on the Workspace, Log, Update, and Conflict views show a **Compare** button. Working-copy diffs compare BASE against the live file; Log and Update revision diffs export each revision as raw bytes, so image and binary content survives the export, and files added or deleted in that revision export as empty placeholders. Text conflicts open a three-pane merge with BASE, local, and repository (Beyond Compare writes the merged result back to the working copy). Enter the executable under **Custom path** and select Save when a preset is not found; **Test** launches the tool with a sample pair.
- **SVN settings:** detected version and path, custom executable, Detect, and Apply.
- **Network proxy:** Off, Automatic (read the macOS, Windows, or GNOME system proxy, falling back to `https_proxy`/`http_proxy`), or Manual. Manual proxy passwords are stored in the OS secret store.
- **Log:** default number of revisions loaded by the Log page.
- **File filters:** rules are saved locally; they do not modify `svn:ignore` or `svn:global-ignores`.
- **About:** application information.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Previous conflict block | ⌥↑ |
| Next conflict block | ⌥↓ |
| Toggle conflict editor | ⌥E |
| Apply conflict resolution | ⌘Enter (macOS), Ctrl+Enter (Windows/Linux) |
| Open Settings | ⌘, (macOS menu bar) |
| Minimize window | ⌘M (macOS menu bar) |
| Toggle full screen | ⌃⌘F (macOS menu bar) |
| Hide the app | ⌘H (macOS menu bar) |
| Hide other apps | ⌥⌘H (macOS menu bar) |
| Quit the app | ⌘Q (macOS menu bar) |

On macOS the menu bar also carries the standard Edit menu (Undo, Redo, Cut, Copy, Paste, Select
All); items are greyed out while no text field has focus.

Closing the window quits the app on every platform, since the main window has no way to be reopened;
wait for or cancel a running commit, update or checkout first.

## Troubleshooting

| Symptom | Checks |
| --- | --- |
| SVN not found | Install the CLI; set the executable in Settings or the setup overlay |
| Not a working copy | Verify `.svn` exists in the selected folder |
| Checkout fails | The target folder must be absent or empty; verify the URL and permissions |
| Nothing to commit | Add unversioned files first; check the search filter |
| Conflict remains after editing | Apply the resolution; the file is committed separately |
| Authentication or certificate error | Read the original message; approve exceptions only for trusted servers |
| Stash not listed | Return to the workspace path used when it was created |

## Feature boundaries

- Merging has no `svn:mergeinfo` visualization or automatic tree-conflict handling; deleting branches or tags requires the CLI or another client.
- Image previews show one revision at a time; there is no in-app side-by-side view or pixel-difference report, so side-by-side review needs the external compare tool.
- File history and revision diff viewers are not provided; the Log page lists revisions and changed paths.
- Stashes cover whole files only; individual text hunks are not selectable.
- File filter rules are stored but do not hide or exclude files.
- The SVN→Git migration is one-way and writes a local repository only: it never pushes, needs no Git credentials, linearizes merge history, and does not convert `svn:externals`. See [Migrating an SVN repository to Git](migration-to-git.md).
