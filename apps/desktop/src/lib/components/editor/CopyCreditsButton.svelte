<!--
  *Copy the credits*: the text to paste under the video for the sounds whose
  authors must be named. Used by the Sounds tab and the export window, which
  show it only when something is owed.
-->
<script lang="ts">
  import { t } from "../../i18n/i18n.svelte";
  import { soundCredits } from "../../state/soundCredits.svelte";
  import Button from "../../ui/Button.svelte";
  import Icon from "../../ui/Icon.svelte";
</script>

<Button onclick={() => void soundCredits.copy()} title={soundCredits.text}>
  <Icon name={soundCredits.hasJustBeenCopied ? "check" : "copy"} size={14} />
  <span aria-live="polite">{t(soundCredits.hasJustBeenCopied ? "sounds.creditsCopied" : "sounds.copyCredits")}</span>
</Button>
