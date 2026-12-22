<!-- What the quit shortcut shows while it has to be held: the bar fills for as long as the host waits. -->
<script lang="ts">
  import { fade } from "svelte/transition";
  import { on } from "../../lib/bridge";

  let label = $state<string | null>(null);

  $effect(() =>
    on("quitHeld", (data) => {
      label = data.label;
    }),
  );
</script>

{#if label}
  <div class="hold-to-quit float-surface" role="status" transition:fade={{ duration: 150 }}>
    {label}
    <span class="track" aria-hidden="true"><span class="fill"></span></span>
  </div>
{/if}

<style>
  .hold-to-quit {
    position: fixed;
    top: 50%;
    left: 50%;
    translate: -50% -50%;
    display: grid;
    justify-items: center;
    gap: 10px;
    padding: 14px 18px;
    border-radius: var(--radius-chip);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    pointer-events: none;
    z-index: var(--z-tip);
  }

  .track {
    width: 180px;
    height: 5px;
    overflow: hidden;
    border-radius: var(--radius-sm);
    background: var(--bg-active);
  }

  .fill {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--text-primary);
    transform-origin: left;
    animation: hold 1s linear both;
  }

  @keyframes hold {
    from {
      transform: scaleX(0);
    }
  }
</style>
