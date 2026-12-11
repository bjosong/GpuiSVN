# Migrating an SVN repository to Git

English | [简体中文](migration-to-git.zh-CN.md)

GpuiSVN converts the history of an SVN repository into a **new local Git repository**. It is a one-way export: the SVN repository is only read, the Git result is never pushed, and no Git credentials are involved.

Updated: 2026-12-11.

## Requirements

- A working Subversion client (same as the rest of the app; nothing is bundled).
- A local `git` command, because the migration streams commits through `git fast-import`. Git is detected, never bundled — the same stance as Subversion.
- Free disk space for a second copy of the repository history.

## Entry points

- **Wizard**: click the migration icon in the top toolbar, to the right of **Cleanup** (tooltip *Migrate to Git…*), right-click a working copy in the sidebar and choose **Migrate to Git…**, or use the button on the properties page. Six steps: source and scope → authors → layout → review → running → result.
- **Command line**:

  ```bash
  GpuiSVN --migrate-to-git /path/to/new-repo \
    --source=/path/to/working-copy \
    --history=full \
    --trunk-name=main \
    --email-domain=example.com
  ```

  `--history` accepts `full`, `snapshot`, or `from:N`. Add `--resume` to continue an interrupted run. The command prints the migration report and exits; it never opens a window.

## History granularity

| Choice | Result |
| --- | --- |
| Full history | Every revision in the selected range becomes a commit. |
| From revision N | Only revisions `N..HEAD` are exported. The first commit is an orphan root with no parent, so history before `N` is genuinely absent from Git. |
| Snapshot only | One commit holding the current tree, no history. |

## Layout mapping

The default layout matches the standard `trunk` / `branches` / `tags` scheme and is editable in the wizard:

- `<trunk>` → the main branch (`main` by default).
- `<branches>/<name>` → `refs/heads/<name>`; a copy or rename of a branch becomes commits on that branch.
- `<tags>/<name>` → `refs/tags/<name>`, created when the tag first appears.
- Paths outside the mapped segments are skipped and listed in the report.

## Merge history

SVN merges are **linearized**: one SVN revision produces one single-parent commit per affected ref, and the merge information is kept as an `SVN-Revision:` trailer in the commit message instead of a second parent. Branch topology from `svn:mergeinfo` is therefore not reconstructed.

## Author mapping

The wizard lists every SVN account found in the exported range and asks for a Git name and email. Empty rows fall back to `<svn-account>@<default-domain>` and are reported as unmapped. Names containing `<`, `>`, or line breaks are rejected before the run because they would corrupt the fast-import stream.

Mappings are saved per repository UUID, in `migrations/authors-<repository-uuid>.json` under the application data directory, and are reloaded the next time the same repository is migrated.

## Properties

| SVN property | Behaviour |
| --- | --- |
| `svn:executable` | File mode `100755`. |
| `svn:special` | Symlink, mode `120000`, taken from the repository property rather than the disk state. |
| `svn:ignore` | Converted into a `.gitignore` in the same directory. |
| `svn:externals` | **Not converted.** Locations are listed in the report. |
| `svn:mime-type` | Not converted; Git detects binary content itself. |

Renames are emitted as a delete plus an add; Git recognises them as renames by similarity when you inspect the log.

## Interrupting and resuming

- Work is written in batches, one `git fast-import` process per batch, and a batch is durable only when that process exits successfully. A batch size of 200 revisions is used by default.
- **Stop after batch** in the wizard, or the header cancel button, finishes the current batch and writes the report; progress is stored in `gpuisvn-migration-progress.json` next to the migrated repository.
- Reopening the wizard on the same target offers to continue from the last complete batch. Changing the author mapping or the layout invalidates the stored progress, because continuing would produce commits with inconsistent identities.
- A file larger than 256 MB is skipped and reported; one larger than 64 MB is migrated with a warning.

## What this does not do

- No `git push`, no remote configuration, no Git credentials.
- No Git day-to-day UI: committing, diffing, and stashing in GpuiSVN remain SVN operations.
- No `git svn` wrapper and no bundled `svn-all-fast-export`; the SVN reading and the fast-import stream are implemented in `crates/svn-core`.

## Related resources

- [User guide](user-guide.md)
- [Release workflow](releasing.md)
