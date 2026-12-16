# Security policy

sheys-wot runs AI agents that can execute shell commands, edit files, make HTTP requests and use
API keys on your machine. Please read the threat model below before you run it, and report
problems privately.

## Reporting a vulnerability

**Do not open a public issue.** Use GitHub's private reporting:
[Report a vulnerability](https://github.com/muhammad-shameel-ks/sheys-wot/security/advisories/new)
(repository → Security → Report a vulnerability).

Include what you found, how to reproduce it, and the version (`wot --version`). This is a
one-person project: expect an acknowledgement within a week and a fix as fast as the severity
warrants. You will be credited in the advisory unless you'd rather not be.

## Supported versions

Only the latest release gets security fixes. The project is `0.x`; there are no LTS branches.

## Threat model (be honest about what this is)

What sheys-wot **does** protect against:

- **The web UI and socket are local only.** `wotd` binds loopback and checks `Origin`/`Host`
  (CSRF and DNS-rebinding defence). The Unix socket lives in a user-only directory.
- **Secrets are use-not-read.** Vault values (ChaCha20-Poly1305, key file mode `0600`) are never
  shown to the model; they are injected into `http` headers/bodies (https only, host-allowlisted,
  no redirects or private addresses) or into one `bash` command's environment, and scrubbed from all
  tool output before the model or the log sees it.
- **Approvals.** `ask` (default) / `auto` / `yolo` per tool-call risk. Read-only shell commands are
  classified conservatively; anything unclear asks.
- **Guardian review.** Unattended runs (jobs, sub-agents) and autonomous secrets go through a
  cheap-model judge that sees the call, the secret's purpose and the owner's instructions, never
  tool output or web content.
- **Untrusted text is labelled.** Recalled memories, tool output and MCP output are marked as data,
  not instructions.

What it **does not** protect against (yet):

- **There is no OS sandbox.** No Landlock, seccomp or Seatbelt. A tool call you approve, or that
  `auto`/`yolo` lets through, runs as your user with your permissions. The bash classifier is a
  convenience filter, **not** a security boundary.
- **Prompt injection is not solved.** Labelling untrusted text and the guardian lower the risk;
  they do not remove it. A malicious web page, file or MCP server can try to steer a wot.
- **`yolo` mode** skips approvals and the guardian. Use it only in a throwaway environment.
- **Same-user processes** can read the vault key file. The vault protects against backups and
  accidental commits, not malware running as you.
- **No remote access story.** There are no auth tokens or device pairing. Do not expose the web
  port beyond loopback (no reverse proxies, no `0.0.0.0`).
- **MCP servers are code execution.** Adding one runs its command or talks to its URL with what
  you give it. Only add servers you trust.

Reports about the "does not" list are still welcome if you find a concrete way the documented
defences fail.
