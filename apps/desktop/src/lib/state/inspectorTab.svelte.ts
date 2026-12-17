// The inspector's tab (docs/ux.md, "Adjust a clip"): a clip's settings are
// grouped in tabs rather than stacked in one long column. The tab last chosen
// stays chosen from one clip to the next, when the next clip has it.

/** A page of the clip inspector. */
export type InspectorTab = "text" | "picture" | "sound" | "speed" | "color" | "transitions" | "stabilize" | "blur";

class InspectorTabChoice {
  /** The tab the user last chose. */
  chosen = $state<InspectorTab>("picture");

  choose(tab: InspectorTab): void {
    this.chosen = tab;
  }
}

export const inspectorTab = new InspectorTabChoice();

/**
 * The tab to show among `available` (in the order they are drawn): the one last
 * chosen when the clip has it, otherwise the first.
 */
export function tabToShow(available: readonly InspectorTab[], chosen: InspectorTab): InspectorTab | null {
  return available.includes(chosen) ? chosen : (available[0] ?? null);
}
