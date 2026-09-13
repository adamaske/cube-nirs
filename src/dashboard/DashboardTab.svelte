<script lang="ts">
  import { onMount } from "svelte";
  import { sessionLog, sessionsList } from "../lib/ipc/commands";
  import type { CsvRow, SessionLog } from "../lib/types/session";
  import { chartPoints, linePath, markerOffset, sessionStarts, yMax } from "./chart";

  let sessions = $state<CsvRow[]>([]);
  let solves = $state<CsvRow[]>([]);
  let selected = $state<SessionLog | null>(null);
  let selectedLog = $state<string | null>(null);

  onMount(async () => {
    try {
      const d = await sessionsList();
      sessions = d.sessions;
      solves = d.solves;
    } catch {}
  });

  async function openLog(row: CsvRow) {
    try {
      selected = await sessionLog(row.log);
      selectedLog = row.log;
    } catch {}
  }

  const W = 860;
  const H = 300;
  const PAD = 40;
  const points = $derived(chartPoints(solves));
  const ymax = $derived(yMax(points));
  const xs = (x: number) =>
    PAD + (points.length < 2 ? 0 : (x * (W - 2 * PAD)) / (points.length - 1));
  const ys = (v: number) => H - PAD - (v / ymax) * (H - 2 * PAD);
  const starts = $derived(sessionStarts(points));
</script>

{#if points.length}
  <section>
    <h2>Solve time per trial (all sessions)</h2>
    <svg viewBox="0 0 {W} {H}" role="img" aria-label="Solve and plan time per trial">
      {#each [0, 0.25, 0.5, 0.75, 1] as f (f)}
        <line x1={PAD} x2={W - PAD} y1={ys(f * ymax)} y2={ys(f * ymax)} class="grid" />
        <text x={PAD - 6} y={ys(f * ymax) + 4} class="ylab">{(f * ymax).toFixed(0)}</text>
      {/each}
      {#each starts as x (x)}
        <line x1={xs(x)} x2={xs(x)} y1={PAD} y2={H - PAD} class="sep" />
      {/each}
      <path d={linePath(points, "plan", xs, ys)} class="plan" />
      <path d={linePath(points, "solve", xs, ys)} class="solve" />
      {#each points as p (p.x)}
        {#if p.dnf}
          <text x={xs(p.x)} y={ys(p.solve)} class="dnfmark">✕</text>
        {:else}
          <circle cx={xs(p.x)} cy={ys(p.solve)} r="3" class="solvedot" />
          <circle cx={xs(p.x)} cy={ys(p.plan)} r="2.5" class="plandot" />
        {/if}
      {/each}
      <text x={W - PAD} y={PAD - 8} class="legend solve-t">— solve</text>
      <text x={W - PAD - 90} y={PAD - 8} class="legend plan-t">— plan</text>
      <text x={W - PAD - 170} y={PAD - 8} class="legend dnf-t">✕ DNF</text>
    </svg>
  </section>
{/if}

<section>
  <h2>Sessions</h2>
  {#if sessions.length === 0}
    <p class="note">No sessions recorded yet.</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th>subject</th><th>session</th><th>date</th><th>trials</th>
          <th>mean solve (s)</th><th>best (s)</th><th>completed</th><th>comment</th>
        </tr>
      </thead>
      <tbody>
        {#each sessions as r (r.log)}
          <tr class:sel={r.log === selectedLog}>
            <td>{r.subject}</td>
            <td>{r.session}</td>
            <td><button class="link" onclick={() => openLog(r)}>{r.date}</button></td>
            <td>{r.trials_completed}/{r.trials_planned}</td>
            <td>{r.mean_solve_s}</td>
            <td>{r.best_solve_s}</td>
            <td>{r.completed === "1" ? "yes" : "no"}</td>
            <td class="comment">{r.comment}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>

{#if selected}
  <section>
    <h2>
      Session detail — sub {selected.subject} ses {selected.session} ({selected.started.slice(
        0,
        16
      )})
    </h2>
    <h3>Trials</h3>
    <table>
      <thead>
        <tr
          ><th>#</th><th>plan (s)</th><th>solve (s)</th><th>DNF</th><th>break (s)</th><th
            >scramble</th
          ></tr
        >
      </thead>
      <tbody>
        {#each selected.trials as t (t.trial)}
          <tr class:dnfrow={t.dnf}>
            <td>{t.trial}</td>
            <td>{t.plan_s}</td>
            <td>{t.solve_s}</td>
            <td>{t.dnf ? "DNF" : ""}</td>
            <td>{t.break_s ?? ""}</td>
            <td class="scr">{t.scramble}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <h3>Marker timeline</h3>
    <table>
      <thead><tr><th>t (s)</th><th>code</th><th>name</th></tr></thead>
      <tbody>
        {#each selected.markers as m, i (i)}
          <tr>
            <td>{markerOffset(m, selected.markers[0])}</td>
            <td>{m.code}</td>
            <td>{m.name}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </section>
{/if}

<style>
  h2,
  h3 {
    font-size: 1rem;
    color: var(--heading);
  }
  .note {
    color: var(--text-muted);
  }
  svg {
    width: 100%;
    height: auto;
    background: #1b1e24;
    border-radius: 6px;
  }
  .grid {
    stroke: var(--border-soft);
    stroke-width: 1;
  }
  .sep {
    stroke: var(--border);
    stroke-dasharray: 3 3;
  }
  .ylab {
    fill: var(--text-faint);
    font-size: 10px;
    text-anchor: end;
  }
  path {
    fill: none;
    stroke-width: 2;
  }
  .solve {
    stroke: #5b9bd5;
  }
  .plan {
    stroke: var(--warn);
  }
  .solvedot {
    fill: #5b9bd5;
  }
  .plandot {
    fill: var(--warn);
  }
  .dnfmark {
    fill: var(--bad);
    font-size: 12px;
    text-anchor: middle;
  }
  .legend {
    font-size: 11px;
    text-anchor: end;
  }
  .solve-t {
    fill: #5b9bd5;
  }
  .plan-t {
    fill: var(--warn);
  }
  .dnf-t {
    fill: var(--bad);
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 0.85rem;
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
  td.comment,
  td.scr {
    text-align: left;
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  tr.sel {
    background: var(--bg-hover);
  }
  .dnfrow {
    color: var(--bad);
  }
  .link {
    background: none;
    border: none;
    color: var(--link);
    cursor: pointer;
    font: inherit;
    padding: 0;
  }
</style>
