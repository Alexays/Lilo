<script lang="ts">
	import { t } from "../../lib/i18n/state.svelte";

	let {
		active = false,
		targetName = null,
		accentColor = null,
	}: {
		active?: boolean;
		targetName?: string | null;
		accentColor?: string | null;
	} = $props();

	const hintStyle = $derived(
		accentColor ? `--space-move-hint-accent: ${accentColor};` : "",
	);
</script>

{#if active}
	<div class="space-move-hint" style={hintStyle} aria-hidden="true">
		<span class="space-move-hint-dot"></span>
		{#if targetName}
			<span>{t("spaceMoveHint.moveTo", { name: targetName })}</span>
		{:else}
			<span>{t("spaceMoveHint.moveToAnotherSpace")}</span>
		{/if}
	</div>
{/if}

<style>
	.space-move-hint {
		position: absolute;
		left: 50%;
		bottom: calc(100% + 8px);
		z-index: 28;
		display: flex;
		align-items: center;
		gap: 8px;
		height: 28px;
		width: max-content;
		max-width: calc(100% - 16px);
		box-sizing: border-box;
		padding: 0 12px;
		border-radius: var(--radius-chip);
		background: var(--bg-elevated);
		color: var(--text-primary);
		box-shadow: var(--elev-2);
		font-size: var(--font-size-sm);
		white-space: nowrap;
		pointer-events: none;
		transform: translateX(-50%);
		animation: space-move-hint-rise var(--motion-duration-normal) var(--motion-ease-spring);
		--space-move-hint-accent: var(--text-muted);
	}

	.space-move-hint > span:last-child {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.space-move-hint-dot {
		flex: none;
		width: 6px;
		height: 6px;
		border-radius: var(--radius-chip);
		background: var(--space-move-hint-accent);
	}

	@keyframes space-move-hint-rise {
		from {
			opacity: 0;
			transform: translateX(-50%) translateY(8px);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.space-move-hint {
			animation-name: space-move-hint-fade;
		}

		@keyframes space-move-hint-fade {
			from {
				opacity: 0;
			}
		}
	}
</style>
