<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { openEditor } from "../../stores/panels.svelte";
  import { getProfileById } from "../../stores/profiles.svelte";
  import type { SpaceState } from "../../stores/spaces.svelte";
  import { getOpenTabs, isSpaceHydrated } from "../../stores/tabs.svelte";
  import { spaceSurface } from "../../stores/theme.svelte";
  import UiBadge from "../ui/UiBadge.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiListRow from "../ui/UiListRow.svelte";

  let { space }: { space: SpaceState } = $props();

  const profile = $derived(getProfileById(space.profileId)?.name);
  // Only the Spaces shown this session have their tabs here: the others would count none.
  const description = $derived(
    isSpaceHydrated(space.id) ? t("settings.spaces.tabCount", { count: getOpenTabs(space.id).length }) : undefined,
  );
</script>

<UiListRow title={space.name} {description}>
  {#snippet icon()}
    <span class="space-tile" style:--space-color={spaceSurface(space.color)}></span>
  {/snippet}
  {#snippet action()}
    {#if profile}<UiBadge>{profile}</UiBadge>{/if}
    <UiButton variant="ghost" onclick={() => openEditor(space.id)}>{t("settings.spaces.edit")}</UiButton>
  {/snippet}
</UiListRow>

<style>
  .space-tile {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-xs);
    background: color-mix(in srgb, var(--space-color) 22%, transparent);
  }

  .space-tile::after {
    content: "";
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--space-color);
  }
</style>
