# gpui launch research status

- State: working
- Updated (UTC): 2026-12-26T00:27Z
- Phase: research only, no code changes
- Status branch: `status/gpui-launch`
- Task branch: `task/gpui-launch` (read only, unchanged)
- Base: `f21f2f9397f1b9b6a35f69e28db00c5abf268899`
- Upstream tip when checked: `TelegramMessenger/gpui` branch `telegram`, same commit as the base
- Last tested commit: none yet
- Tests run: 0 passed, 0 failed, 0 ignored

## Direction

- Find one significant, eligible gpui bug that blocks people from using Telegram on Linux or Windows, plus a backup.
- Focus on input, lost focus, windows and rendering. Speed work, features, API changes, dependency bugs, cleanup and owned work are out of scope.
- Wait for a go-ahead before any code work.

## Done so far

- Confirmed the fork and the base commit.
- Read `AGENTS.md`, `CONTRIBUTING.md`, `docs/platform-backends.md`, the pull request template and the release note rules at the base.

## Missing access

- The two rules pages could not be read. GitHub access to those repositories is not enabled for this session:
  - https://github.com/TelegramMessenger/telegram-macos/issues/1244
  - https://github.com/TelegramMessenger/Loom/issues/3576
- For the same reason, upstream issues, comments and pull request states are not readable. Public git data (commits, branches, pull request heads) is.

## Skipped checks

- Everything that needs a build. Not started yet.

## Open questions

- None yet.
