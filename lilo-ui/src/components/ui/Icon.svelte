<script lang="ts">
  import { ICONS, type IconName } from "./icons";

  // `stroke` is in screen px: near 1.5 at 16 and up, 1.3 under, where 1.5 reads bold.
  let { name, size = 14, stroke = size < 16 ? 1.3 : 1.5 }: { name: IconName; size?: number; stroke?: number } = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 16 16"
  fill="none"
  stroke="currentColor"
  stroke-width={(stroke * 16) / size}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path d={ICONS[name]} />
</svg>

<style>
  .icon {
    flex: none;
  }
</style>
