<script lang="ts">
  import { onMount } from "svelte";
  import { monitorsList, subjectWindowHide, subjectWindowShow } from "../lib/ipc/commands";
  import type { MonitorInfo, SubjectWindowStatus } from "../lib/types/session";

  let monitors = $state<MonitorInfo[]>([]);
  let choice = $state<number | null>(null);
  let status = $state<SubjectWindowStatus | null>(null);

  onMount(refresh);

  async function refresh() {
    try {
      monitors = await monitorsList();
      if (choice === null || choice >= monitors.length) {
        choice = monitors.find((m) => !m.is_primary)?.index ?? null;
      }
    } catch {}
  }

  async function show() {
    try {
      status = await subjectWindowShow(choice);
    } catch {}
  }

  async function hide() {
    try {
      status = await subjectWindowHide();
    } catch {}
  }
</script>

<section class="subject-display">
  <h2>Subject display</h2>
  <div class="row">
    <select bind:value={choice} onfocus={refresh} aria-label="Monitor for the subject display">
      {#each monitors as m (m.index)}
        <option value={m.index}>
          {m.name} ({m.width}×{m.height}){m.is_primary ? " — primary" : ""}
        </option>
      {/each}
    </select>
    <button onclick={show}>Show</button>
    <button onclick={hide}>Hide</button>
    {#if status}
      <span class="state">{status.visible ? "shown" : "hidden"}</span>
    {/if}
  </div>
  {#if status?.note}
    <p class="note">{status.note}</p>
  {:else if monitors.length === 1}
    <p class="note">Only one monitor is connected.</p>
  {/if}
</section>

<style>
  .subject-display {
    margin: 0.5rem 0 1rem;
  }
  h2 {
    font-size: 1rem;
    color: var(--heading);
  }
  .row {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }
  select,
  button {
    background: var(--bg-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 0.35rem 0.6rem;
    font-size: 0.9rem;
  }
  button {
    cursor: pointer;
  }
  .state,
  .note {
    color: var(--text-muted);
    font-size: 0.85rem;
  }
</style>
