## Summary

<!-- Describe what this PR changes and why. -->

## Area(s) Touched

- [ ] `spec/` (Wire or Local IPC Protocol)
- [ ] `crates/` (`printrelay-core`, `printrelay-transport`, `printrelay-agent`)
- [ ] `gems/printrelay-rails` (Rails Engine)
- [ ] `sdks/typescript` (`@printrelay/protocol`)
- [ ] `templates/` (Starter Templates)
- [ ] `docs/` / `skills/` / `.github/`

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] Rails Engine tests (`cd gems/printrelay-rails && bundle exec rake test`)
- [ ] TypeScript SDK tests (`cd sdks/typescript && pnpm build && pnpm typecheck && pnpm test`)
- [ ] Conformance suite verified against affected backend(s) (if protocol/backend changed)
- [ ] No secrets, tokens, or vertical-specific strings added
