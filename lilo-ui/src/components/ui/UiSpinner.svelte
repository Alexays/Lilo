<!-- Something loading: a grey track and a violet arc. Mount it only while loading; it shows after 300 ms. -->
<script lang="ts">
  let { size = 16 }: { size?: 12 | 16 | 24 } = $props();

  // Radius, stroke, then arc and gap lengths: a quarter turn of arc at each size.
  const RING = { 12: [4.75, 1.5, "8.4 29.8"], 16: [6.25, 1.75, "11 39.3"], 24: [9.5, 2, "16.7 59.7"] } as const;
  const [r, stroke, dash] = $derived(RING[size]);
</script>

<svg class="ui-spinner" width={size} height={size} viewBox="0 0 {size} {size}" fill="none" aria-hidden="true">
  <circle class="track" cx={size / 2} cy={size / 2} {r} stroke-width={stroke} />
  <circle class="arc" cx={size / 2} cy={size / 2} {r} stroke-width={stroke} stroke-dasharray={dash} stroke-linecap="round" />
</svg>

<style>
  /* --spinner-track and --spinner-arc let a filled button draw it in white. */
  .ui-spinner {
    flex: none;
    animation:
      ui-spinner-show 0s 300ms both,
      ui-spinner-turn 900ms linear infinite;
  }

  .track {
    stroke: var(--spinner-track, var(--border));
  }

  .arc {
    stroke: var(--spinner-arc, var(--accent-ring));
  }

  @keyframes ui-spinner-show {
    from {
      opacity: 0;
    }
  }

  @keyframes ui-spinner-turn {
    to {
      rotate: 360deg;
    }
  }

  :global(html.window-unfocused) .ui-spinner {
    animation-play-state: paused;
  }

  /* A spinner is information, not decoration: it keeps turning under Reduce motion. */
  @media (prefers-reduced-motion: reduce) {
    .ui-spinner {
      animation-duration: 0s, 900ms !important;
      animation-iteration-count: 1, infinite !important;
    }
  }
</style>
