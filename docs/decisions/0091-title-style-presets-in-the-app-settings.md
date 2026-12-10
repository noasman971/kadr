# 0091. Title style presets: built into Kadr, or saved in the app's settings

- Status: Accepted
- Date: 2026-12-10

## Context

With titles styled (decision 0090), users want to reuse a look: save the current
title's style under a name, apply it to other titles, and start from a few tasteful
looks Kadr ships. Claude should be able to list and apply them too. Where saved looks
live decides who sees them.

## Options considered

1. **In the project (`.kadr`).** A project carries its looks to another computer. But a
   channel's look is saved once and used in every video: kept per project, it has to be
   copied into each new project, and Claude, working on another project, would not see
   it.
2. **In the app's settings**, a file next to `claude-access.json` (decision 0031) in
   the app's configuration folder. Every project offers every saved look; `kadr-mcp`
   finds the file next to the settings file it is given (`--kadr-settings`), so Claude
   sees the same looks as the app, in file mode too.
3. **Both** (settings, plus the looks a project uses). More to explain, and a title
   linked to a look that changes later would change videos already finished.

## Decision

- **Built-in looks** live in `kadr-core` (`built_in_title_style_presets`), named by an id
  (`soft_shadow`, `bold_outline`, `caption_box`, `highlight`, `neon`, `cinematic`,
  `pop`) that the app translates and Claude reads with a one-line description. They use
  the bundled Inter font, so they look the same everywhere, and are written for a 100 px
  font.
- **Saved looks** live in `title-style-presets.json` in the app's configuration folder
  (`%APPDATA%\org.kadr.desktop` on Windows), never in projects. The file has its own
  `format_version`; `kadr-engine`'s `title_style_presets` reads and writes it, every
  change reading it again and writing it whole through a temporary file. Entries a
  version cannot read (written by a newer Kadr) are kept when the file is written back;
  a file of a newer format is reported and never overwritten.
- A saved look's name is trimmed, at most 60 characters, and may not be a built-in id
  (in any case); saving under a used name replaces that look (the app says so before).
- **Applying a look copies it**: the title keeps its words, size and alignment, and the
  look's lengths (spacing, outline, shadow, glow, box) are scaled from the size it was
  made for to the title's. Titles do not stay linked to the look: changing or deleting
  a saved look never changes a video already made.
- Claude lists them with `list_title_styles` and applies one with `preset` on
  `add_text` or `edit_text` (before the other values given), or passes a whole `style`.
  Saving and deleting looks is the user's, in the app.
- Tests never touch the user's file: the toolbox has no presets file unless the host
  sets one (`KadrToolbox::set_title_style_presets_file`), and tests give one in a
  temporary folder.

## Consequences

- A look saved once is offered in every project, in the app and to Claude.
- A project opened on another computer keeps its titles' looks (they are copied into
  each title), but not the saved looks themselves.
- If the style model gains a field, the presets file needs the same care as the
  project file: a newer `format_version` and an upgrade of older entries.
