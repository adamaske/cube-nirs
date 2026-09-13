<script lang="ts">
  import { onMount } from "svelte";
  import { confirm, open } from "@tauri-apps/plugin-dialog";
  import {
    audioStatus,
    configGet,
    configSet,
    lslStatus,
    nextSessionNumber,
    projectDirGet,
    projectDirSet,
    sessionStart,
  } from "../lib/ipc/commands";
  import { keyAction } from "../lib/keys";
  import { abort, advance, dnf, events, state as snap, tick } from "../lib/session";
  import {
    DEFAULT_CONFIG,
    type AdvanceMode,
    type AudioStatus,
    type LslStatus,
    type ProjectDirInfo,
    type SessionConfig,
  } from "../lib/types/session";
  import SubjectDisplayControl from "./SubjectDisplayControl.svelte";
  import { ADVANCE_LABELS, SELF_PACED, STATE_LABELS, fmt, isLive } from "./labels";

  let { active }: { active: boolean } = $props();

  // The seed field is blank for "derive from the start time".
  let cfg = $state<Omit<SessionConfig, "seed"> & { seed: number | string | null }>({
    ...DEFAULT_CONFIG,
    seed: "",
  });
  let advanceMode = $state<AdvanceMode>("both");
  let lsl = $state<LslStatus | null>(null);
  let audio = $state<AudioStatus | null>(null);
  let project = $state<ProjectDirInfo | null>(null);
  let sessionTouched = $state(false);
  let arming = $state(false);

  const live = $derived(isLive($snap.state));
  const inSession = $derived($snap.state !== "idle");
  const advanceLabel = $derived(ADVANCE_LABELS[$snap.state] ?? "ADVANCE");
  const stateLabel = $derived(STATE_LABELS[$snap.state] ?? $snap.state);

  onMount(async () => {
    try {
      const saved = await configGet();
      cfg = { ...saved.config, seed: saved.config.seed ?? "" };
      advanceMode = saved.advance_mode;
    } catch {}
    try {
      lsl = await lslStatus();
    } catch {}
    try {
      audio = await audioStatus();
    } catch {}
    try {
      project = await projectDirGet();
    } catch {}
    await refreshSessionNumber();
  });

  function toConfig(): SessionConfig {
    return {
      ...cfg,
      subject: Number(cfg.subject),
      session: Number(cfg.session),
      trials: Number(cfg.trials),
      rest_pre: Number(cfg.rest_pre),
      rest_post: Number(cfg.rest_post),
      scramble_len: Number(cfg.scramble_len),
      seed: cfg.seed === "" || cfg.seed === null ? null : Number(cfg.seed),
    };
  }

  async function refreshSessionNumber() {
    if (sessionTouched || !project?.writable) return;
    try {
      cfg.session = await nextSessionNumber(Number(cfg.subject));
    } catch {}
  }

  async function chooseProjectDir() {
    const picked = await open({ directory: true, multiple: false, title: "Project directory" });
    if (typeof picked !== "string") return;
    try {
      project = await projectDirSet(picked);
      await refreshSessionNumber();
    } catch {}
  }

  async function start() {
    arming = true;
    try {
      const config = toConfig();
      await configSet(config, advanceMode);
      await sessionStart(config, advanceMode);
      audio = await audioStatus();
    } catch {
      // commands.ts has already shown the reason
    } finally {
      arming = false;
    }
  }

  function doAdvance() {
    void advance($snap.state, "experimenter");
  }

  async function doAbort() {
    const yes = await confirm("Abort the session? The recording cannot be resumed.", {
      title: "Abort session",
      kind: "warning",
    });
    if (yes) await abort();
  }

  function onKey(e: KeyboardEvent) {
    if (!active || !live) return;
    const action = keyAction(e, "main");
    if (action === "advance") {
      e.preventDefault();
      doAdvance();
    } else if (action === "dnf" && $snap.state === "solve") {
      e.preventDefault();
      void dnf();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<SubjectDisplayControl />

{#if !live}
  <section class="setup">
    <h2>New session</h2>
    <div class="project">
      <span class="label">Project directory</span>
      <code class:bad={!project?.writable}>{project?.path ?? "not chosen"}</code>
      <button onclick={chooseProjectDir}>Choose…</button>
    </div>
    {#if project?.error}
      <p class="bad">{project.error}</p>
    {/if}
    <div class="grid">
      <label
        >subject
        <input type="number" min="1" bind:value={cfg.subject} onchange={refreshSessionNumber} />
      </label>
      <label
        >session
        <input
          type="number"
          min="1"
          bind:value={cfg.session}
          oninput={() => (sessionTouched = true)}
        />
      </label>
      <label>trials <input type="number" min="1" bind:value={cfg.trials} /></label>
      <label>rest pre (s) <input type="number" min="0" step="1" bind:value={cfg.rest_pre} /></label>
      <label
        >rest post (s) <input type="number" min="0" step="1" bind:value={cfg.rest_post} /></label
      >
      <label>scramble length <input type="number" min="1" bind:value={cfg.scramble_len} /></label>
      <label>seed (blank = auto) <input type="number" bind:value={cfg.seed} /></label>
      <label>stream name <input type="text" bind:value={cfg.stream_name} /></label>
      <label
        >advance source
        <select bind:value={advanceMode}>
          <option value="both">both</option>
          <option value="experimenter">experimenter only</option>
          <option value="subject">subject only</option>
        </select>
      </label>
      <label class="wide">comment <input type="text" bind:value={cfg.comment} /></label>
      <label class="check"
        ><input type="checkbox" bind:checked={cfg.no_lsl} /> no LSL (dry run)</label
      >
      <label class="check"><input type="checkbox" bind:checked={cfg.no_beep} /> no beep</label>
    </div>
    <p class="status">
      LSL:
      {#if lsl == null}checking…{:else if lsl.available}<span class="ok"
          >outlet support built in</span
        >{:else}<span class="bad">unavailable — {lsl.error}</span>{/if}
    </p>
    {#if audio?.device === "missing"}
      <p class="status warn">No audio output device: the cues will be silent.</p>
    {/if}
    <button class="big start" onclick={start} disabled={arming || !project?.writable}>
      {arming ? "ARMING…" : "ARM SESSION"}
    </button>
    {#if $snap.state === "done" || $snap.state === "aborted"}
      <p class="note">Previous session {$snap.state}. Results below.</p>
    {/if}
  </section>
{/if}

{#if inSession}
  <section class="live">
    <div class="banner state-{$snap.state}">
      <div class="statename">{stateLabel}</div>
      <div class="trial">
        {#if $snap.trial > 0}trial {$snap.trial} / {$snap.trials_planned}{/if}
      </div>
      <div class="clock">
        {#if $tick?.remaining != null}{fmt($tick.remaining)} s left{/if}
        {#if $tick?.elapsed != null}{fmt($tick.elapsed)} s{/if}
      </div>
    </div>

    {#if $snap.state === "configured" || $snap.state === "break"}
      <div class="scramble">
        <h3>Scramble</h3>
        <code>{$snap.scramble}</code>
        {#if $snap.state === "configured"}
          <p class="note">
            Scramble the cube, confirm Aurora is recording with the '{cfg.stream_name}' stream
            selected, then start.
          </p>
        {/if}
      </div>
    {/if}

    {#if live}
      <div class="controls">
        <button class="big" disabled={!SELF_PACED.includes($snap.state)} onclick={doAdvance}>
          {advanceLabel}<small>(spacebar)</small>
        </button>
        <button class="dnf" disabled={$snap.state !== "solve"} onclick={() => void dnf()}>
          DNF {#if $snap.dnf_pending}✓{/if}<small>(d)</small>
        </button>
        <button class="abort" onclick={doAbort}>ABORT</button>
      </div>
    {/if}

    <div class="results">
      <h3>Trials</h3>
      <table>
        <thead>
          <tr><th>#</th><th>plan (s)</th><th>solve (s)</th><th>DNF</th><th>break (s)</th></tr>
        </thead>
        <tbody>
          {#each $snap.results as t (t.trial)}
            <tr class:dnfrow={t.dnf}>
              <td>{t.trial}</td>
              <td>{fmt(t.plan_s)}</td>
              <td>{fmt(t.solve_s)}</td>
              <td>{t.dnf ? "DNF" : ""}</td>
              <td>{fmt(t.break_s)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <div class="eventlog">
      <h3>Events</h3>
      <ul>
        {#each [...$events].reverse() as e, i (i)}
          <li class={e.kind}><span class="t">{e.t}</span> {e.text}</li>
        {/each}
      </ul>
    </div>
  </section>
{/if}

<style>
  h2,
  h3 {
    font-size: 1rem;
    color: var(--heading);
  }
  .project {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    margin-bottom: 0.8rem;
  }
  .project .label {
    font-size: 0.8rem;
    color: var(--text-muted);
  }
  .project code {
    background: var(--bg-raised);
    padding: 0.3rem 0.5rem;
    border-radius: 4px;
    font-size: 0.85rem;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0.6rem 1rem;
  }
  label {
    display: flex;
    flex-direction: column;
    font-size: 0.8rem;
    color: var(--text-muted);
    gap: 0.2rem;
  }
  label.wide {
    grid-column: span 2;
  }
  label.check {
    flex-direction: row;
    align-items: center;
    gap: 0.4rem;
    margin-top: 1rem;
  }
  input,
  select {
    background: var(--bg-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 0.35rem 0.5rem;
    font-size: 0.95rem;
  }
  .status {
    font-size: 0.85rem;
  }
  .ok {
    color: var(--ok);
  }
  .bad {
    color: var(--bad);
  }
  .warn {
    color: var(--warn);
  }
  .note {
    color: var(--text-muted);
    font-size: 0.85rem;
  }

  button {
    cursor: pointer;
    border: none;
    border-radius: 6px;
    font-size: 1rem;
    color: white;
    background: var(--bg-raised);
    padding: 0.35rem 0.8rem;
  }
  button:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .big {
    padding: 1rem 2rem;
    font-size: 1.25rem;
    font-weight: 600;
    background: var(--accent);
    display: flex;
    flex-direction: column;
    align-items: center;
  }
  small {
    font-size: 0.7rem;
    font-weight: 400;
    opacity: 0.7;
  }
  .start {
    margin-top: 1rem;
    background: var(--go);
  }
  .controls {
    display: flex;
    gap: 1rem;
    margin: 1.2rem 0;
    align-items: stretch;
  }
  .dnf {
    background: var(--warn);
    padding: 0 1.5rem;
    display: flex;
    flex-direction: column;
    justify-content: center;
    align-items: center;
  }
  .abort {
    background: var(--danger);
    padding: 0 1.5rem;
    margin-left: auto;
  }

  .banner {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    background: var(--bg-raised);
    border-left: 6px solid var(--accent);
    padding: 0.8rem 1rem;
    margin: 1rem 0;
    border-radius: 4px;
  }
  .banner.state-solve {
    border-color: var(--go);
  }
  .banner.state-plan {
    border-color: var(--warn);
  }
  .banner.state-rest_pre,
  .banner.state-rest_post {
    border-color: #666;
  }
  .banner.state-aborted {
    border-color: var(--bad);
  }
  .statename {
    font-size: 1.4rem;
    font-weight: 700;
  }
  .clock {
    font-variant-numeric: tabular-nums;
    font-size: 1.4rem;
  }

  .scramble code {
    display: block;
    font-size: 1.3rem;
    background: var(--bg-raised);
    padding: 0.8rem;
    border-radius: 4px;
    letter-spacing: 0.08em;
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 0.9rem;
  }
  th,
  td {
    text-align: right;
    padding: 0.3rem 0.6rem;
    border-bottom: 1px solid var(--border-soft);
  }
  th:first-child,
  td:first-child {
    text-align: left;
  }
  .dnfrow {
    color: var(--bad);
  }

  .eventlog ul {
    list-style: none;
    padding: 0;
    max-height: 14rem;
    overflow-y: auto;
    font-family: ui-monospace, monospace;
    font-size: 0.78rem;
  }
  .eventlog .t {
    color: var(--text-faint);
    margin-right: 0.5rem;
  }
  .eventlog .rejected {
    color: #d0a060;
  }
  .eventlog .ended {
    color: var(--heading);
  }
  .eventlog .dnf {
    color: var(--bad);
  }
</style>
