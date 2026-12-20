<script lang="ts">
  import { on, postMessage } from "../../lib/bridge";
  import { t } from "../../lib/i18n/state.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiModal from "../ui/UiModal.svelte";

  let visible = $state(false);
  $effect(() => on("peekChanged", (event) => visible = event.visible));
  const close = () => postMessage("closePeek");
  const open = () => postMessage("openPeek");
</script>

{#if visible}
  <UiModal zone="peek" title={t("agents.markdown.preview")} width={960} oncancel={close} onbackdrop={close} ondefault={open}>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Stitch routes keyboard focus to the hosted document.) -->
    <stitch-surface role="document" name="peek" tabindex="0" onfocus={() => postMessage("focusPeek")} aria-label={t("agents.markdown.preview")}></stitch-surface>
    {#snippet actions()}
      <UiButton size="md" onclick={close}>{t("common.close")}</UiButton>
      <UiButton size="md" variant="primary" icon="external" onclick={open}>{t("historyPage.openInNewTab")}</UiButton>
    {/snippet}
  </UiModal>
{/if}

<style>
  stitch-surface {
    height: min(68vh, 720px);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
</style>
