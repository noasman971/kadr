<!--
  *On every clip*: the other clips of the track become like this one for one
  setting (decision record 0158). Not shown when there is no other clip.
-->
<script lang="ts">
  import type { CopiedSetting } from "../../api/types";
  import { hasOtherClipsToChange, hasSeveralPictureTracks } from "../../color/readyLooks";
  import { t } from "../../i18n/i18n.svelte";
  import { editor } from "../../state/editor.svelte";
  import Button from "../../ui/Button.svelte";

  interface Props {
    clipId: number;
    setting: CopiedSetting;
    openingIdentity: number | null;
  }

  let { clipId, setting, openingIdentity }: Props = $props();

  function copy(): void {
    void editor.edit({ type: "copySettingsToClips", clipId, setting }, openingIdentity);
  }
</script>

{#if hasOtherClipsToChange(editor.view, clipId)}
  <Button title={t("looks.onEveryClipHint")} onclick={copy}>
    {t(hasSeveralPictureTracks(editor.view) ? "looks.onEveryClipOfTrack" : "looks.onEveryClip")}
  </Button>
{/if}
