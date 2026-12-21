<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { answerRemoval, removalPrompt } from "../../stores/folderRemoval.svelte";
  import UiConfirmModal from "../ui/UiConfirmModal.svelte";

  const prompt = $derived(removalPrompt());
</script>

{#if prompt}
  <UiConfirmModal
    visible
    {...prompt}
    confirmLabel={t("common.delete")}
    confirmAction={() => answerRemoval(true)}
    cancelAction={() => answerRemoval(false)}
  />
{/if}
