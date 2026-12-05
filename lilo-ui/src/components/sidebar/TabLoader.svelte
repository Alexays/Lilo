<style>
  /* Nothing for the first 300 ms: a fast load never flashes a spinner. */
  .tab-loader {
    display: block;
    width: 16px;
    height: 16px;
    contain: strict;
    opacity: 0;
    animation: tab-loader-show var(--motion-duration-fast) 300ms forwards;
  }

  .tab-loader circle {
    fill: none;
    stroke-width: 1.75;
  }

  .track {
    stroke: var(--border);
  }

  /* About 30 s of turns, then rest: a load that never finishes must not keep WebKit's display link running. */
  .arc {
    stroke: var(--accent-ring);
    stroke-linecap: round;
    stroke-dasharray: 11 39.3;
    transform-origin: center;
    animation: tab-loader-spin 900ms linear 34;
  }

  @keyframes tab-loader-show {
    to {
      opacity: 1;
    }
  }

  @keyframes tab-loader-spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* A spinner keeps turning under Reduce motion: it is the state, not decoration. */
  @media (prefers-reduced-motion: reduce) {
    .arc {
      animation-duration: 900ms !important;
      animation-iteration-count: 34 !important;
    }
  }
</style>

<svg class="tab-loader" viewBox="0 0 16 16" aria-hidden="true">
  <circle class="track" cx="8" cy="8" r="6.25" />
  <circle class="arc" cx="8" cy="8" r="6.25" />
</svg>
