<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { keyAction } from "../lib/keys";
  import { advance, connect, state as snap, tick } from "../lib/session";
  import { SUBJECT_BUTTON_LABELS, breakElapsedText, subjectCanAdvance } from "./display";

  // The display is a visual stimulus (occipital recording): constant
  // mid-grey, no motion, no numbers during trials. Its CSS is complete here
  // and in subject.html; it imports no shared stylesheet.

  let disconnect: (() => void) | null = null;

  onMount(async () => {
    disconnect = await connect();
  });
  onDestroy(() => disconnect?.());

  const showButton = $derived(subjectCanAdvance($snap.advance_mode, $snap.state));
  const buttonLabel = $derived(SUBJECT_BUTTON_LABELS[$snap.state] ?? "ADVANCE");
  const elapsed = $derived(breakElapsedText($snap.state, $tick));

  function doAdvance() {
    void advance($snap.state, "subject");
  }

  function onKey(e: KeyboardEvent) {
    if (!showButton) return;
    if (keyAction(e, "subject") === "advance") {
      e.preventDefault();
      doAdvance();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<main>
  {#if $snap.state === "rest_pre" || $snap.state === "rest_post"}
    <div class="cross">+</div>
  {:else if $snap.state === "plan"}
    <div class="word">PLAN</div>
  {:else if $snap.state === "solve"}
    <div class="word">SOLVE</div>
  {:else if $snap.state === "break"}
    <div class="break">
      <div class="scramble">{$snap.scramble}</div>
      <div class="elapsed">{elapsed}</div>
    </div>
  {:else if $snap.state === "done"}
    <div class="word small">Session complete.</div>
  {:else if $snap.state === "configured"}
    <div class="word small">Waiting to start…</div>
  {:else if $snap.state === "aborted"}
    <div class="word small">Session stopped.</div>
  {:else}
    <div class="cross dim">+</div>
  {/if}

  {#if showButton}
    <button onclick={doAdvance}>{buttonLabel}</button>
  {/if}
</main>

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: #808080;
    color: #1a1a1a;
    font-family: system-ui, sans-serif;
    cursor: none;
    overflow: hidden;
  }
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4vh;
  }
  .cross {
    font-size: 12vh;
    font-weight: 300;
  }
  .cross.dim {
    opacity: 0.4;
  }
  .word {
    font-size: 14vh;
    font-weight: 700;
    letter-spacing: 0.06em;
  }
  .word.small {
    font-size: 6vh;
    font-weight: 400;
  }
  .break {
    text-align: center;
  }
  .scramble {
    font-family: ui-monospace, monospace;
    font-size: 6vh;
    max-width: 90vw;
    line-height: 1.4;
  }
  .elapsed {
    margin-top: 3vh;
    font-size: 4vh;
    font-variant-numeric: tabular-nums;
    min-height: 5vh;
  }
  button {
    font-size: 4.5vh;
    padding: 3vh 8vw;
    border: 2px solid #1a1a1a;
    border-radius: 12px;
    background: #8f8f8f;
    color: #1a1a1a;
    cursor: none;
  }
  button:active {
    background: #999;
  }
</style>
