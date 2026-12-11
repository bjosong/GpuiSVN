# GpuiSVN quick start

English | [简体中文](QUICKSTART.zh-CN.md)

From opening a working copy to a reviewed commit. The [user guide](docs/user-guide.md) covers every page in more detail.

Applies to the current source. Updated: 2026-11-26.

Confirm the project and file status first, review the diff, and commit only what belongs to the current task. Refresh, Update, Commit, and Revert have different effects.

![Workspace with the project sidebar, file status list, and diff preview](docs/images/screenshots/en-workspace-light.png)

Screenshots use fictional projects, paths, and diffs.

## Contents

- [Prepare SVN and open a working copy](#prepare-svn-and-open-a-working-copy)
- [Understand the workspace](#understand-the-workspace)
- [Update before committing](#update-before-committing)
- [Select files and commit](#select-files-and-commit)
- [Resolve conflicts](#resolve-conflicts)
- [Stash unfinished work](#stash-unfinished-work)
- [Inspect properties](#inspect-properties)
- [Browse the log and run blame](#browse-the-log-and-run-blame)
- [Configure the application](#configure-the-application)
- [Troubleshooting and command reference](#troubleshooting-and-command-reference)

## Prepare SVN and open a working copy

### Install and detect SVN

GpuiSVN does not bundle SVN. Install the SVN CLI first (for example `brew install subversion`, `apt install subversion`, or SlikSVN on Windows).

Settings → SVN executable shows the detected path and version. Select Detect to search again, or enter the full path of a custom `svn` executable and select Apply. The status bar shows the active source and version.

### Open an existing working copy

1. Select Add local copy at the bottom of the project sidebar, or Open working copy on the welcome screen.
2. Choose the working-copy root that contains `.svn` metadata. A downloaded ZIP or an ordinary folder is not a working copy.
3. Wait for the status scan, then confirm the path and file list.
4. The sidebar keeps every workspace you have opened; select an entry to switch back to it.

### Check out a repository

Select Add remote copy to open Checkout. Enter the repository URL and a local folder that is absent or empty, then select Check out. The new working copy opens automatically when checkout finishes.

## Understand the workspace

The status badges show counts for Changed, Unversioned, Conflicted, and Missing, plus All. Select a badge to filter the list, or type in the search box to match paths.

Selecting a file loads its diff on the right. The header shows the compared revisions, for example `r120 → r121`.

| Status | Meaning | Available actions |
| --- | --- | --- |
| Changed M | A versioned file has local changes | View diff, stash, revert |
| Added A | Scheduled for version control | View diff, revert the schedule |
| Deleted D | Scheduled for versioned deletion | View diff, revert the schedule |
| Replaced R | An existing entry is replaced | View diff, revert the schedule |
| Unversioned ? | Exists locally but is not versioned | Add to version control, delete, stash unversioned |
| Conflicted C | SVN cannot reconcile changes automatically | Resolve |
| Missing ! | A versioned item is absent from disk | Revert, or schedule its deletion |

Row buttons act on a single file. Revert changes discards uncommitted local changes and does not rewrite repository history. Delete unversioned file removes the local target without using the recycle bin.

The toolbar, which also serves as the window title bar, provides Refresh, open in folder, VS Code, and terminal shortcuts, theme and language toggles, and Settings. The open-in shortcuts use macOS applications.

## Update before committing

1. Save editor content and back up or stash unfinished work you need.
2. Open Update. Check runs a remote status query and lists incoming revisions; up to 200 entries are requested.
3. Select Update now and wait. The Update result lists changed files, and the workspace refreshes automatically.
4. Resolve conflicts before committing. Update retrieves remote changes; it never commits local work.

## Select files and commit

1. Open Commit. Only files with a scheduled change are listed, including property-only changes.
2. Tick the files for this task, or use Select all and Clear. Use the search box to narrow the candidates.
3. Review each file's diff in the workspace before committing.
4. Write a required commit message, then select Commit.
5. The status bar shows the final SVN output, for example the committed revision. Refresh and confirm that no intended change remains.

Unversioned files must first be added from the workspace. A commit after adding keeps the addition in the working copy until it is committed.

## Resolve conflicts

Selecting a conflicted file opens the conflict editor in the diff area.

- **Text:** compare Local, Base, and Repository content. Choose a side for each block, take the whole local or repository version, or select Edit here to adjust the merged result. The merged preview updates as you choose.
- **Property:** pick the local or repository value per property, or edit it manually.
- **Tree:** file edit/delete conflicts offer a working or delete choice; other tree conflicts are confirmed after you handle them in another tool.

Keyboard shortcuts: previous block (⌥↑), next block (⌥↓), toggle editor (⌥E), apply (⌘Enter on macOS, Ctrl+Enter elsewhere).

Apply writes the result and marks the conflict resolved locally. Review the final diff and commit the resolution separately.

## Stash unfinished work

Stashes are stored in local application data and belong to the workspace path. They are not SVN shelves or shared team backups.

- **Whole file:** select a changed file and select Stash file in the diff header. The change is saved as a patch and removed from the working copy.
- **Unversioned content:** with an unversioned file or directory selected, select Stash unversioned. Binary files and empty directories are included, and the item is removed from the working copy.

Open Stash to apply or delete records. Working copy stashes and unversioned snapshots are listed separately. Stash records use fixed labels; the current version does not name them individually or stash individual text hunks.

## Inspect properties

The Properties page shows a project tree and a recursive search box. Selecting a file or directory displays its revision, schedule, size, and link target, and lists its SVN properties.

Enter a property name and value, then select Save property to add or update it. Delete by name removes the selected property. Property changes stay local until you commit them.

## Browse the log and run blame

The Log page queries commit history for the current workspace. Enter a keyword and select Search; the number of loaded revisions comes from Settings → Log. Selecting a revision shows its message and changed paths.

The Blame page takes a workspace-relative path, such as `src/main.rs`, and lists the revision, author, and text of every line, equivalent to `svn blame`.

## Configure the application

- **Appearance:** switch between light and dark themes, and between Simplified Chinese and English.
- **SVN settings:** inspect the detected executable, set a custom path, and run Detect and Apply.
- **Log:** set the default number of loaded revisions.
- **File filters:** rules are saved locally. They do not modify `svn:ignore` or `svn:global-ignores`.

## Troubleshooting and command reference

| Symptom | Checks |
| --- | --- |
| SVN not found | Install the CLI, then use Settings → SVN executable or restart |
| Not a working copy | Check for `.svn` in the folder; check out the project first if needed |
| Checkout fails | The local folder must be absent or empty, and the URL must be reachable |
| Nothing to commit | Unversioned files must be added first; check the path filter |
| Conflict after update | Resolve in the workspace, review the diff, then commit |
| Authentication or certificate failure | Read the original error; approve exceptions only for trusted servers |
| Stash not listed | Return to the workspace path where it was created; check application data |

| Action | Command |
| --- | --- |
| Refresh | `svn status` |
| Update | `svn update` |
| Commit | `svn commit` |
| Diff | `svn diff` |
| Log | `svn log` |
| Blame | `svn blame` |
| Checkout | `svn checkout` |
| Add | `svn add` |
| Revert | `svn revert` |
| Resolve | `svn resolve` |

When reporting a problem, include the application version, operating system, reproduction steps, expected result, and the complete error. Remove passwords, tokens, and sensitive repository URLs before sharing screenshots.

### Related resources

- [Downloads](https://github.com/bjosong/GpuiSVN/releases)
- [Issue tracker](https://github.com/bjosong/GpuiSVN/issues)
- [Complete user guide](docs/user-guide.md)
