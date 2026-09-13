<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { confirm } from "@tauri-apps/plugin-dialog";
  import Toasts from "./lib/Toasts.svelte";
  import { appQuit } from "./lib/ipc/commands";
  import { EVENTS, listenTo } from "./lib/ipc/events";
  import { connect, connected } from "./lib/session";
  import DashboardTab from "./dashboard/DashboardTab.svelte";
  import SessionTab from "./session/SessionTab.svelte";

  let tab = $state<"session" | "dashboard">("session");
  const cleanups: (() => void)[] = [];

  onMount(async () => {
    cleanups.push(await connect());
    cleanups.push(
      await listenTo(EVENTS.appCloseBlocked, async () => {
        const quit = await confirm(
          "A session is live. Abort it and quit? The recording cannot be resumed.",
          {
            title: "Quit cube-nirs",
            kind: "warning",
            okLabel: "Abort and quit",
            cancelLabel: "Keep running",
          }
        );
        if (quit) await appQuit();
      })
    );
  });

  onDestroy(() => cleanups.forEach((c) => c()));
</script>

<main>
  <header>
    <h1>cube-nirs</h1>
    <nav>
      <button class:active={tab === "session"} onclick={() => (tab = "session")}>Session</button>
      <button class:active={tab === "dashboard"} onclick={() => (tab = "dashboard")}>
        Dashboard
      </button>
    </nav>
    <span class="conn" class:ok={$connected}>{$connected ? "connected" : "connecting…"}</span>
  </header>

  <!-- The session tab stays mounted so its live view and keys survive a tab switch. -->
  <div hidden={tab !== "session"}>
    <SessionTab active={tab === "session"} />
  </div>
  {#if tab === "dashboard"}
    <DashboardTab />
  {/if}
</main>

<Toasts />

<style>
  main {
    max-width: 920px;
    margin: 0 auto;
    padding: 1rem 1.5rem 3rem;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 1.5rem;
  }
  h1 {
    font-size: 1.2rem;
    letter-spacing: 0.05em;
  }
  nav {
    display: flex;
    gap: 0.25rem;
  }
  nav button {
    background: none;
    border: none;
    border-bottom: 2px solid transparent;
    color: var(--text-muted);
    font-size: 0.95rem;
    padding: 0.3rem 0.8rem;
    cursor: pointer;
  }
  nav button.active {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .conn {
    margin-left: auto;
    color: var(--bad);
    font-size: 0.85rem;
  }
  .conn.ok {
    color: var(--ok);
  }
</style>
