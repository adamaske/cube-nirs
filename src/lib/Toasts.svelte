<script lang="ts">
  import { toasts } from "./toasts.svelte";
</script>

<div class="toast-stack">
  {#each toasts.items as toast (toast.id)}
    <div class="toast {toast.kind}" role="alert">
      <span class="msg">{toast.message}</span>
      <button class="dismiss" onclick={() => toasts.dismiss(toast.id)} aria-label="Dismiss"
        >✕</button
      >
    </div>
  {/each}
</div>

<style>
  .toast-stack {
    position: fixed;
    right: 16px;
    bottom: 16px;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    max-width: 420px;
    z-index: 1000;
  }
  .toast {
    display: flex;
    gap: 0.5rem;
    align-items: flex-start;
    padding: 0.6rem 0.8rem;
    border-radius: 6px;
    background: var(--bg-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-left: 4px solid var(--ok);
    font-size: 0.85rem;
  }
  .toast.error {
    border-left-color: var(--bad);
  }
  .msg {
    flex: 1;
    word-break: break-word;
  }
  .dismiss {
    background: none;
    border: none;
    color: var(--text-muted);
    cursor: pointer;
  }
</style>
