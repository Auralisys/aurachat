<p align="center">
  <a href="https://auralisys.com/">
    <img src="desktop/assets/logo-auralisys.svg" width="72" height="72" alt="Auralisys" />
  </a>
</p>

<h1 align="center">AuraChat</h1>

<p align="center">
  Your AI workspace on your computer. Your conversations in your pocket.
</p>

<p align="center">
  <a href="#dashboard-and-activity-board">Dashboard &amp; Board</a> ·
  <a href="#design-prototypes">Design prototypes</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#getting-started">Get started</a> ·
  <a href="desktop/RELEASING.md">Release runbook</a> ·
  <a href="https://auralisys.com/">Auralisys</a>
</p>

---

AuraChat connects a desktop AI gateway to a Flutter mobile companion. Bring your
own OpenAI-compatible provider, work with local projects, and follow the same
conversations from your phone. Model calls and local tools run on the selected
computer, with explicit project permissions.

**Development preview.** Windows desktop and Android companion are the primary
tested platforms. macOS build configuration and desktop updating are included;
the macOS update flow still needs verification on a real Mac. The iOS project is
present, but building and testing it requires macOS and Xcode.

## Dashboard and Activity Board

The **Dashboard** is the desktop home screen after sign-in and setup. Open a
card to see a task in progress, an active Super agent or a chat running on this
computer. A direct link to a chat still takes you straight to the conversation.

![Desktop Dashboard with individual task, agent and chat cards above the token and cost charts](<AuraChat's vault/Content/Design/Riferimenti/dashboard-0.1.13.png>)

The two daily charts show tokens and estimated USD cost for the last **7, 30 or
90 days**. Filter by project or agent, or expand the daily table for exact
values. Usage is recorded on this desktop: days before recording began aren't
backfilled, and requests without a known price aren't counted as free.

The mobile companion opens on the same Dashboard, so running work is visible
at launch. Its sidebar swaps the main content between Dashboard, Chats and
projects, and Skills, as on the desktop. Filters are horizontally scrolling
chips. Tap or drag across a chart to read a day, and tap a card to open its
chat. This requires desktop 0.3.0 or later (relay protocol 12).

<img src="AuraChat's%20vault/Content/Design/Riferimenti/dashboard-mobile.png" alt="Mobile Dashboard home with filter chips above task, agent and chat cards" width="280">

![Activity Board with four columns, showing an interrupted task, work in progress, a delivery awaiting review and an accepted task](<AuraChat's vault/Content/Design/Riferimenti/board-0.1.13.png>)

The **Activity Board** tracks one objective per card, not one card per chat.
Here's how a task moves from request to delivery:

1. **To do.** Add a title and, optionally, a description, project and agent.
   An assigned agent picks it up when free; an unassigned task stays here.
   Agents can also create a task when they plan or delegate real work.
2. **In progress.** The selected model supplies a short title and a time
   estimate for generated tasks. Actual time counts work, not waits or time
   with the app closed. Project chats and delegated steps stay under the same
   objective. Interrupted work returns to **To do** until you choose **Resume**.
3. **To review.** Open the task to see whether the agent needs an answer or
   has delivered a result. **Open chat** lets you correct that objective without
   creating a duplicate. Only you can mark a delivery complete; cards aren't
   moved by dragging.
4. **Completed.** Delete an accepted task after confirmation, or let it expire
   after seven days. This removes its task history and linked agent-created
   work chats, not the original conversation or a chat returned to you.

The sidebar lists agent-created project chats **under the agent while active**,
not in Projects or Recents. After delivery, the chat is still reachable from
the agent's message card and the task detail. Chats you assign with `@` stay
in your project. The unread badge follows what you actually viewed in the
foreground on desktop or the connected companion.

### Design prototypes

The two screenshots above show the **implemented UI with synthetic data**.
For the original design, open the [eight-screen Super agents prototype](<AuraChat's vault/Content/Design/Riferimenti/super-agent-anteprima/super-agent-anteprima.html>)
in a browser from a local checkout. It includes the agent directory, org chart,
training and notifications. The [expanded sidebar](<AuraChat's vault/Content/Design/Riferimenti/desktop-shell-sidebar.png>)
and [collapsed sidebar](<AuraChat's vault/Content/Design/Riferimenti/desktop-shell-sidebar-compressa.png>)
show the original desktop shell. The [design guide](<AuraChat's vault/Content/Design/UIUX - Overview.md>)
explains which patterns the current app keeps.

## Made for work that moves between devices

- **One conversation, multiple screens.** Shared account, conversation history,
  live progress, approvals and completion notifications. A second computer on
  the same account also gets your Super agents and client notes; the Activity
  Board, timers and budget usage stay on each computer.
- **Your provider, your models.** DeepSeek presets or an OpenAI-compatible
  endpoint, with provider configuration managed by the desktop.
- **Know what each chat costs.** Token usage in compact `k`/`M` form, cache hits,
  reasoning and per-model breakdown, with a USD estimate from the bundled
  DeepSeek price list (off-peak discount included) or your own per-model prices.
- **Local project tools.** Files, commands, Git and MCP integrations operate on
  the gateway computer, within the permissions you grant.
- **A desktop app that stays out of the way.** System tray operation, local
  dictation, live Markdown with code copy and **Run in terminal** for shell
  snippets, live terminal cards for agent commands, compact reasoning previews, a docked
  summary that opens with existing conversations, and a separate tabbed side panel for browser pages, Git and
  conversation tools. Long pasted text folds into editable inline line-count
  chips; the complete text is sent. Streaming respects your reading position, with a jump-to-latest
  control and per-conversation reading memory for the current session.
- **Show the model what you mean.** Attach or paste images, place numbered
  comments on them, or open links in a built-in browser beside the chat and
  attach an annotated screenshot of the page (Windows).
- **Signed desktop updates.** Startup checks, automatic installation when a new
  version is available and automatic restart. Windows updates do not recreate
  desktop shortcuts.

## How it works

```text
Flutter companion  <---- Firebase relay ---->  Desktop gateway
Android / iOS        Auth · Firestore · FCM    Tauri 2 · Rust
                                                    |
                                           Model provider APIs
                                           Local project tools
```

The companion does not execute tools on your phone or receive model-provider
API keys. It sends requests to the selected gateway and displays progress and
results. The gateway must remain online for remote execution.

**This is not an offline-only system.** Account data, provider configuration,
conversation history and relay data use Firebase. Model requests go to the
configured provider. Local tools run as the desktop user's account, not inside
an operating-system sandbox.

## Getting started

### Desktop

Prerequisites: Rust stable, Tauri CLI 2 and the
[Tauri platform requirements](https://v2.tauri.app/start/prerequisites/).
Windows needs the Microsoft C++ build tools and WebView2; macOS needs Xcode
Command Line Tools.

From the repository root on Windows:

```powershell
Set-Location desktop
cargo tauri dev
```

On macOS, from the repository root:

```sh
cd desktop
cargo tauri dev --config src-tauri/tauri.macos.conf.json
```

Sign in with an account enabled for the configured Firebase project, then
configure your model provider. The repository contains public Firebase client
identifiers, not administrative access. Running your own deployment also
requires your own Firebase project configuration and owner-scoped rules.

See the [desktop documentation](desktop/README.md) for permissions, integrations,
builds and platform details.

### Mobile companion

Install the Flutter SDK and Android development tools. From the repository root:

```powershell
Set-Location mobile
flutter pub get
flutter run
```

Use the same account as the desktop and select the gateway computer. iOS builds
require a Mac, Xcode and Apple signing/provisioning; iOS push also requires APNs
configuration.

See the [mobile documentation](mobile/README.md) for Firebase setup, notifications
and the relay protocol.

## Repository

- [`desktop/`](desktop/) — Tauri/Rust gateway and static web frontend.
- [`mobile/`](mobile/) — Flutter companion for Android and iOS.
- [`functions/`](functions/) — Firebase notification delivery.
- [`AuraChat's vault/`](<AuraChat's vault/>) — architecture, design decisions and
  development notes, readable as Markdown or in Obsidian.

The desktop and mobile versions are independent. Keeping both apps in this
repository does not require building or releasing them together.

## Builds and updates

Build locally on the target operating system; GitHub hosts the release files
but does not have to compile them. The
[release runbook](desktop/RELEASING.md) covers versioning, signing keys, generated
`latest.json`, Windows/macOS publishing and first-install requirements.
The Windows-first workflow includes a Mac handoff: after pulling the repository,
run `bash desktop/scripts/release-macos.command`. It builds the exact Windows
release commit and adds the Mac packages to the same release. Initial tool
authorizations and a secure, one-time transfer of the signing key are required.

A normal source push does **not** publish an app update. Updates use public
release downloads, so the installed app needs no GitHub account or token.
Publishing still requires repository write access. Never embed a GitHub token
or the private update-signing key in the app.

## Project status and distribution

AuraChat is under active development, not a hardened multi-tenant service.
Review project permissions before allowing local commands or installing MCP
servers and skills.

Before redistributing the source or binaries, complete the publication checklist
in the release runbook, including Git history privacy and third-party asset
licensing. This repository does not yet declare a project-wide license; bundled
dependencies retain their own licenses and notices.

---

Built by [Auralisys](https://auralisys.com/) — custom apps, websites and software.
