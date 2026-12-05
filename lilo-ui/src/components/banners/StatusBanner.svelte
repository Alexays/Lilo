<!-- A panel's last action result: dismissed by its close button or after a few seconds. -->
<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { announce } from "../../lib/announce";
  import UiIconButton from "../ui/UiIconButton.svelte";

  let { status = $bindable() }: { status: { level: string; message: string } | null } = $props();

  $effect(() => {
    if (!status) return;
    announce(status.message);
    const timer = setTimeout(() => (status = null), 4000);
    return () => clearTimeout(timer);
  });
</script>

{#if status}
  <div class="status-banner" class:status-error={status.level === "error"}>
    <span>{status.message}</span>
    <UiIconButton icon="close" size={20} label={t("common.close")} onclick={() => (status = null)} />
  </div>
{/if}

<style>
  .status-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 40px;
    padding: 6px 6px 6px 14px;
    border-radius: var(--radius-md);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
    font-size: var(--font-size-sm);
  }

  .status-banner.status-error {
    color: var(--danger-text);
    background: color-mix(in srgb, var(--danger) 12%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--danger-text) 35%, transparent);
  }
</style>
