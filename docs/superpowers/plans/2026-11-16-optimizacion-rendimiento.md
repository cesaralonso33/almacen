# Performance Optimization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Improve response time for expediente search, dashboard/reports, and desktop sync without changing user-visible contracts or authorization/custody semantics.

**Architecture:** First measure query and UI call costs against a local test database, then make bounded changes: remove avoidable serialized database/API work, add only indexes shown to help the real query plan, and coalesce overlapping sync triggers. Preserve PostgreSQL as the authority and SQLite outbox/cursor transaction guarantees.

**Tech Stack:** Rust, Axum, SQLx, PostgreSQL, Tauri 2, Svelte 5, TypeScript, SQLite.

**Spec:** `docs/superpowers/specs/2026-11-16-optimizacion-rendimiento-design.md`

## Global Constraints

- Do not change API contracts, permission checks, custody rules, or official/offline semantics.
- No cache may bypass server authorization or revocation behavior.
- Do not run load tests against production or modify/restart the VPS from this session.
- Preserve the pre-existing uncommitted TLS/documentation changes in `infra/` and `docs/DESPLIEGUE.md`.
- Do not claim production latency improvement without measurements on the VPS and representative data.

## Review Focus

- Empty search results must still return correct total, state summary and facets; covered in Task 1 search tests.
- Search metacharacters and Unicode must preserve the endpoint's current pattern-matching behavior and never break SQL; covered in Task 1 query tests.
- Dashboard counts must remain role-scoped, particularly for non-warehouse users; covered in Task 2 authorization/count tests.
- Simultaneous timer and user-triggered sync must not duplicate push/pull work or advance the cursor prematurely; covered in Task 3 sync coordination tests.
- A sync failure must remain visible and must not prevent later retry; covered in Task 3 retry test.

---

### Task 1: Measure and optimize expediente search

**Files:**
- Modify: `server/src/api/consultas.rs`
- Modify: `server/tests/busqueda.rs`
- Create only if query-plan evidence supports an index: `server/migrations/0008_busqueda_expedientes.sql`

**Interfaces:**
- Consumes: existing `BusquedaExpedientes` query inputs and existing JSON response shape.
- Produces: identical response fields and filtering/authorization behavior, with a measured lower query cost.

- [ ] **Step 1: Add regression coverage** in `server/tests/busqueda.rs` for empty result sets, Unicode text, `%`/`_` pattern input preserving current `ILIKE` semantics, and consistent totals/facets.
- [ ] **Step 2: Run the focused tests** with `cargo test --test busqueda`; verify new tests pass before changing query implementation.
- [ ] **Step 3: Capture the current query plan** for the production search predicates using `EXPLAIN (ANALYZE, BUFFERS)` against an isolated local test database with representative rows; record row count and timings in the progress doc. Never run this against production.
- [ ] **Step 4: Implement the smallest evidence-backed optimization** in `consultas.rs`: eliminate unnecessary serial waits among independent count/page/summary/facet queries, or consolidate them if the query plan shows that is cheaper. Keep the JSON contract unchanged.
- [ ] **Step 5: Add a PostgreSQL index migration only if the measured plan confirms benefit** and the required operator class/extension is available in the supported PostgreSQL deployment; keep migration additive and include a rollback note in the progress documentation.
- [ ] **Step 6: Re-run focused and full server tests** with `cargo test --test busqueda` and `cargo test`.

### Task 2: Reduce dashboard and report loading latency

**Files:**
- Modify: `server/src/api/consultas.rs`
- Modify: `server/tests/consultas.rs`
- Modify: `desktop/src/lib/paneles/Inicio.svelte` only if consolidating independent requests is beneficial.
- Modify: `desktop/src/lib/paneles/Reportes.svelte`

**Interfaces:**
- Consumes: existing dashboard and report endpoints and their existing response fields.
- Produces: unchanged JSON and UI behavior; independent report requests may execute concurrently.

- [ ] **Step 1: Extend dashboard tests** to assert exact role-scoped counts for warehouse and regular-user roles, including zero-count states.
- [ ] **Step 2: Run** `cargo test --test consultas dashboard_refleja_los_conteos_operativos` and verify the regression test passes before changing SQL.
- [ ] **Step 3: Replace the dashboard's independent sequential count round-trips** with one aggregate statement or a bounded concurrent query group, choosing the form with the clearest plan and preserving all existing filters.
- [ ] **Step 4: Change report loading** to start dashboard, pedidos and altas requests concurrently while preserving the existing partial-failure behavior (one failed panel must not erase successful panels).
- [ ] **Step 5: Verify** with `cargo test --test consultas`, `npm run check` and `npm run build`.

### Task 3: Coalesce overlapping desktop sync triggers

**Files:**
- Modify: `desktop/src-tauri/src/lib.rs`
- Modify: `desktop/src-tauri/src/sync.rs` or a focused sync-coordination module if needed for a testable helper.
- Modify: `desktop/src/lib/estado.svelte.ts` only if Rust-side coordination alone does not cover UI busy/status behavior.

**Interfaces:**
- Consumes: existing Tauri `sincronizar` command and local sync engine.
- Produces: overlapping timer/manual/action triggers share or skip in-flight sync rather than starting duplicate network work; failures still surface and a later trigger retries normally.

- [ ] **Step 1: Add a unit test for the sync coordinator** proving a second concurrent trigger does not start a second transport cycle and that a failed first cycle releases the coordinator for retry.
- [ ] **Step 2: Run the focused test** with `cargo test` filtered to the new coordinator test and verify it fails for the current uncoordinated behavior.
- [ ] **Step 3: Implement single-flight coordination** using an async-safe primitive; never hold a blocking `std::sync::Mutex` guard across `.await`.
- [ ] **Step 4: Keep the sync outbox idempotency and pull cursor transaction unchanged**; test those existing guarantees alongside the coordinator.
- [ ] **Step 5: Verify** with `cargo test` in `desktop/src-tauri` and `npm run check` in `desktop`.

### Final verification

- [ ] Run `cargo check` and `cargo test` in `server`.
- [ ] Run `cargo test` in `desktop/src-tauri`.
- [ ] Run `npm run check` and `npm run build` in `desktop`.
- [ ] Run `git diff --check`; inspect the diff to confirm unrelated TLS edits remain untouched.
- [ ] Update `docs/PROGRESO.md` with exact commands/results and distinguish local benchmark evidence from unverified production behavior.
