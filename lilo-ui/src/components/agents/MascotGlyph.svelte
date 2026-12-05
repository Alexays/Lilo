<!-- Lilo's mascot, the one mark of Agents. Every motion runs on an event (appearance, hover, a change of mood),
     never on a timer, stops under Reduce motion and pauses while the window is in the background. -->
<script lang="ts">
  let {
    outlined = false,
    size = 16,
    mood = "idle",
  }: { outlined?: boolean; size?: number; mood?: "idle" | "working" | "waiting" } = $props();
</script>

<svg class="mascot-glyph {mood}" class:outlined width={size} height={size} viewBox="0 0 22 22" aria-hidden="true">
  {#if mood === "waiting"}<circle class="halo" cx="11" cy="11" r="9.25" />{/if}
  <g class="hop">
    <circle class="body" cx="11" cy="11" r="9.25" />
    <g class="look">
      <g class="eyes">
        <ellipse cx="7.5" cy="10" rx="1.8" ry="2.3" />
        <ellipse cx="14.5" cy="10" rx="1.8" ry="2.3" />
      </g>
    </g>
  </g>
</svg>

<style>
  .mascot-glyph {
    flex: none;
    overflow: visible;
  }

  .body {
    fill: var(--on-color);
    stroke: var(--agents);
    stroke-width: 1.5;
  }

  .eyes {
    fill: var(--agents);
    transform-box: fill-box;
    transform-origin: center;
    animation: mascot-blink 200ms var(--motion-ease-standard);
  }

  /* Drawn in the text color, like the toolbar glyphs beside it. */
  .outlined .body {
    fill: none;
    stroke: currentColor;
  }

  .outlined .eyes {
    fill: currentColor;
  }

  /* Hovering the control that holds it blinks it about every 3 s, from the first frame. */
  :global(:is(button, a, [role="button"], [role="option"], [role="menuitem"], [role="treeitem"], [role="tab"], [draggable="true"]):hover) .eyes {
    animation: mascot-blink-hover 3s var(--motion-ease-standard) infinite;
  }

  /* A 30 s run, then still: a turn left running must not keep the display link up. */
  .working .hop {
    animation: mascot-hop 700ms var(--motion-ease-standard) 43;
  }

  .working .look {
    animation: mascot-look 2.4s linear 12;
  }

  .halo {
    fill: var(--agents);
    opacity: 0;
    transform-box: fill-box;
    transform-origin: center;
    animation: mascot-halo 1.6s ease-out 2;
  }

  :global(html.window-unfocused) .mascot-glyph * {
    animation-play-state: paused;
  }

  @media (prefers-reduced-motion: reduce) {
    .mascot-glyph * {
      animation: none !important;
    }
  }

  @keyframes mascot-blink {
    50% {
      transform: scaleY(0.15);
    }
  }

  @keyframes mascot-blink-hover {
    0%,
    6.7%,
    100% {
      transform: none;
    }

    3.3% {
      transform: scaleY(0.15);
    }
  }

  @keyframes mascot-hop {
    50% {
      transform: translateY(-1px);
    }
  }

  @keyframes mascot-look {
    25% {
      transform: translateX(-1.2px);
    }

    75% {
      transform: translateX(1.2px);
    }
  }

  @keyframes mascot-halo {
    from {
      opacity: 0.45;
      transform: scale(0.85);
    }

    to {
      opacity: 0;
      transform: scale(1.5);
    }
  }
</style>
