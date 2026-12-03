# 0071. The app proves itself to `kadr-mcp` before any call goes to it

- Status: Accepted
- Date: 2026-12-03

## Context

[Decision 0030](0030-claude-edits-the-open-app-through-a-local-pipe.md) passes Claude's
tool calls from `kadr-mcp` to the open desktop app through a local pipe named after
the user: `\\.\pipe\kadr-app-<user>` on Windows, a Unix socket elsewhere. It says that
other users' programs cannot talk to the link, and that `first_pipe_instance` stops
another program from taking the name first.

A review found that this protects the **app**, not `kadr-mcp`. Windows pipe names
are shared by every session of the computer: while the app is closed, a program of
another account can create `\\.\pipe\kadr-app-sam` first, with an access list of its
own. `kadr-mcp` then opens it like any file and sends it every call: tool names,
arguments (file paths, subtitle and title text) and the allowed folders. Its answers
reach Claude as tool output, and it can keep a call waiting forever (the read had no
time limit). When Sam opens Kadr, the app cannot create its pipe and only says so on
its error output, which a release build does not show. On Linux without
`XDG_RUNTIME_DIR`, the socket is `/tmp/kadr-app-<user>.sock`, which another user can
create first too. The threat needs a hostile second account on the same computer,
but the record promised more than the link did.

Constraints: no `unsafe` (the workspace denies it), so no Windows security API
called by hand; existing Claude Desktop configurations must keep working with no
action by the user; when the app cannot be reached, `kadr-mcp` works on the project
file as before.

## Options considered

1. **Check who owns the pipe.** On Windows, ask for the server's process
   (`GetNamedPipeServerProcessId`), open its token and compare its user with ours; on
   Unix, `SO_PEERCRED` and the socket file's owner. Exact, but every step is a
   system call that the standard library and `tokio` do not offer: `unsafe` code, or
   a new dependency on the Windows API crates, with code paths for each system.
2. **A secret only the user can read, and a challenge.** The app keeps a random key
   in a file of the user's own data folder, which other accounts cannot open.
   Before sending anything, `kadr-mcp` sends a random challenge; the app answers with
   the challenge signed with the key (HMAC-SHA-256). A program that does not know
   the key cannot answer, and gets nothing but random bytes. Pure Rust, the same code
   on every system; it proves "a program that can read this user's files", which is
   exactly the trust 0030 gave the link.
3. **A pipe name nobody can guess.** A random name written in the same private file.
   A squatter cannot take a name it does not know, but a program that sees the list
   of pipes (any program can) learns it once the app runs, and takes it after the
   next restart; nothing tells `kadr-mcp` it is talking to someone else.

## Decision

Option 2.

- **The key.** 32 random bytes from the operating system (`getrandom`), in base64,
  in `claude-link.key` of the app's folder of the user's local data:
  `%LOCALAPPDATA%\org.kadr.desktop\` on Windows (the folder Tauri uses for the app's
  local data, which inherits the profile's access list: the user, the system and
  administrators), `~/Library/Application Support/org.kadr.desktop/` on macOS,
  `~/.local/share/org.kadr.desktop/` elsewhere. Both programs find the same file even
  though Claude Desktop starts `kadr-mcp` with few environment variables
  (`LOCALAPPDATA` and the home folder are among them; `XDG_DATA_HOME` is not, so it is
  not used). `kadr_app_link::link_key_file` computes the path for both sides.
- **Who writes it.** The app, when it starts listening (`server::serve`): it keeps
  the key it finds, or writes a new one (a missing or damaged file; on Unix, a file
  that other users may read) to a temporary file created for the user only (mode
  `0600` on Unix) and renamed over the old one, so a reader never sees half a key.
  The app reads the file again for every connection, so it always signs with the key
  `kadr-mcp` reads, even if two apps started together. `kadr-mcp` only reads it.
- **The exchange** (`PROTOCOL_VERSION` 2). One line of JSON each:
  1. `kadr-mcp` → `{ protocol_version, challenge_base64 }`, 32 new random bytes;
  2. app → `{ protocol_version, proof_base64 }`, HMAC-SHA-256 of a fixed context
     sentence and the challenge, with the key;
  3. `kadr-mcp` compares in constant time, then sends the request as before, and the
     app answers as before.

  The app has **5 seconds** (`PROOF_TIME_LIMIT`) to let the connection in and prove
  itself; it answers in microseconds, without waiting for any of its work. Opening
  the address never blocks (a Unix socket whose queue is full included): it is
  inside the same limit. HMAC is written out in
  `key.rs` over `sha2` (a dozen lines, checked against RFC 4231's examples) rather
  than adding a crate.
- **What `kadr-mcp` does.**

  | Situation | Outcome |
  |---|---|
  | No program at the address (with or without a key file: the app is closed, or never ran) | File mode, as before |
  | The program proves itself | The call goes to the app, as before |
  | Wrong proof, no proof in time, something else answered, the key file is damaged, or a program listens but there is no key file | **Nothing is sent**; the call runs on the project file, and the answer starts with a note saying a program did not prove it is the Kadr app and what the user can do |
  | The address cannot be opened: refused (another account's pipe, or an app run as administrator, whose pipe the user's programs may not open), busy for 2 seconds, or not let in within the time limit | **Nothing is sent**; the call runs on the project file, with a note saying the app's address could not be opened |

  The reason in the note is `kadr-mcp`'s own words, never the other program's text.
- **Old versions.** An older `kadr-mcp` sends its request first; the app answers
  that it speaks protocol 2 and both must be updated, and the older `kadr-mcp` runs
  the call on the file with that note. A newer `kadr-mcp` with an older app finds no
  key file (or, if a newer app ran before, gets a line that is not a proof): file
  mode, with the note.
- **What stays.** The pipe name, `first_pipe_instance`, the refusal of remote
  clients and the Unix socket's mode `0600` stay: they keep other users from
  writing to the app's pipe. The app does not authenticate `kadr-mcp`: as 0030 says,
  any program of the user can already read the user's files, the key included.
- **The app keeps listening.** Other accounts may still open the pipe to read it
  (Windows' default access list for a pipe). The app lets any client go that sends
  no line within 5 seconds (`server::CLIENT_TIME_LIMIT`), and a connection that
  fails before it is let in only costs that connection: the next instance of the
  pipe is always created before the previous one is dropped, so the name is never
  free for another program while the app runs. An access list for the user alone
  would need the Windows security API, so `unsafe` code, which the constraints
  above rule out.

## Consequences

- A program of another account that takes the app's address gets a random
  challenge and nothing else: no tool call, no path, no text, no allowed folder. It
  cannot hold a call for more than 5 seconds, and it cannot put text in Claude's
  conversation. A program that keeps the address busy or refuses the connection
  does not turn the tools off either: the calls run on the project file.
- Nothing changes for the user: the configuration Claude Desktop uses is the same,
  the app writes its key the first time it starts, and `kadr-mcp` finds it.
- If the key file is deleted while the app runs, calls go to the project file, with
  the note, until the app is started again.
- One more file in the user's data folder, never shown and never synced (the local
  data folder is not roamed).
- The app still cannot listen when another program holds its address, and still
  only says so on its error output; Claude, however, is told on every call.
- Programs of the same user remain trusted, as in 0030.
