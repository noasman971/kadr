// What the title tools offer, in the interface's words (decision record 0155):
// the names of the templates, letterings, animations and fonts' categories the
// back end lists by id (`text_library.rs`), and the lists put in groups.
//
// No package imports: the phone imports this file too. A test of the back end
// (`text_library.rs`) checks that every id it lists has its words in both
// languages.

import type {
  FontEntry,
  TextAnimationKind,
  TextLibraryView,
  TextLoopKind,
  TextTemplateEntry,
} from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

export function templateLabel(id: string): MessageKey {
  return `textTemplate.name.${id}` as MessageKey;
}

export function templateCategoryLabel(category: string): MessageKey {
  return `textTemplate.category.${category}` as MessageKey;
}

export function fontCategoryLabel(category: string): MessageKey {
  return `font.category.${category}` as MessageKey;
}

export function animationLabel(kind: TextAnimationKind): MessageKey {
  return `textAnimation.kind.${kind}`;
}

export function loopLabel(kind: TextLoopKind): MessageKey {
  return `textLoop.kind.${kind}`;
}

/** Things listed under one heading. */
export interface LabelledGroup<Item> {
  id: string;
  label: MessageKey;
  items: Item[];
}

/** The templates, category by category. */
export function templatesByCategory(library: TextLibraryView): Array<LabelledGroup<TextTemplateEntry>> {
  return library.templateCategories.map((category) => ({
    id: category,
    label: templateCategoryLabel(category),
    items: library.templates.filter((template) => template.category === category),
  }));
}

/** Kadr's fonts, each once, under its main category. */
export function fontsByCategory(library: TextLibraryView): Array<LabelledGroup<FontEntry>> {
  return library.fontCategories.map((category) => ({
    id: category,
    label: fontCategoryLabel(category),
    items: library.fonts.filter((font) => font.categories[0] === category),
  }));
}
