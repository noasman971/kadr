// Texts in the phone's language: French if it speaks French, English
// otherwise. The mobile app's own texts are in `messages.*.ts`; undo steps and
// errors take the desktop's (`$desktop/i18n/messages.*.ts`), since both apps
// share the back end that names them.

import { isCommandError } from "$desktop/api/types";
import { formatEditableNumber } from "$desktop/ui/numberText";
import type { MessageKey } from "$desktop/i18n/messages.en";
import { englishMessages } from "$desktop/i18n/messages.en";
import { frenchMessages } from "$desktop/i18n/messages.fr";

import { mobileEnglishMessages, type MobileMessageKey } from "./messages.en";
import { mobileFrenchMessages } from "./messages.fr";

export type Language = "fr" | "en";

/** French if the system speaks French, English otherwise. */
export function systemLanguage(): Language {
  const tags = typeof navigator === "undefined" ? [] : (navigator.languages ?? [navigator.language]);
  return tags.some((tag) => tag.toLowerCase().startsWith("fr")) ? "fr" : "en";
}

const language = systemLanguage();

/** The mobile text for `key`, with `{name}` placeholders filled. */
export function translate(key: MobileMessageKey, parameters: Record<string, string | number> = {}): string {
  const messages = language === "fr" ? mobileFrenchMessages : mobileEnglishMessages;
  return fill(messages[key], parameters);
}

/** A number as the language writes it ("1.5", "1,5"), with at most `fractionDigits` decimals. */
export function formatNumber(value: number, fractionDigits: number): string {
  return formatEditableNumber(value, fractionDigits, language);
}

/**
 * One of the desktop's texts (a title look's or an animation's name), shared
 * because both apps offer the same choices, with `{name}` placeholders filled.
 */
export function translateDesktopText(key: MessageKey, parameters: Record<string, string | number> = {}): string {
  return fill(desktopText(key) ?? key, parameters);
}

/** An undo label (`splitClip`) as words ("split a clip"); the label itself when unknown. */
export function translateUndoLabel(label: string): string {
  return desktopText(`undo.${label}`) ?? label;
}

/** A failure's sentence for an error code (`exportFailed`), `null` when unknown. */
export function translateErrorCode(code: string): string | null {
  return desktopText(`error.${code}`);
}

/**
 * A sentence for any failure: the desktop's sentence for a back-end error's
 * code, with the file's name; the engine's own words when there is none. The
 * phone's pickers do not name the file they could not copy: a sentence that
 * starts with the name would start with nothing.
 */
export function describeEditorFailure(error: unknown): string {
  if (isCommandError(error)) {
    const sentence = translateErrorCode(error.code);
    if (sentence === null) {
      return error.details;
    }
    if (!error.fileName && sentence.startsWith("{name}")) {
      return translate("editor.fileUnreadable");
    }
    return fill(sentence, { name: error.fileName ? `“${error.fileName}”` : "" })
      .replace(/\s+/g, " ")
      .trim();
  }
  return error instanceof Error ? error.message : String(error);
}

function desktopText(key: string): string | null {
  if (!(key in englishMessages)) {
    return null;
  }
  const messageKey = key as MessageKey;
  return (language === "fr" ? frenchMessages[messageKey] : undefined) ?? englishMessages[messageKey];
}

function fill(template: string, parameters: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (placeholder, name: string) =>
    name in parameters ? String(parameters[name]) : placeholder,
  );
}
