// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
import { onScopeDispose } from "vue";
import { Icon } from "./icons.ts";

export const ThemeChoice = { System: "system", Light: "light", Dark: "dark" } as const;
export type ThemeChoice = (typeof ThemeChoice)[keyof typeof ThemeChoice];

export const THEME_CHOICES: Record<ThemeChoice, { label: string; icon: Icon }> = {
  [ThemeChoice.System]: { label: "Theme of the system", icon: Icon.Monitor },
  [ThemeChoice.Light]: { label: "Light theme", icon: Icon.Sun },
  [ThemeChoice.Dark]: { label: "Dark theme", icon: Icon.Moon },
};

const THEME_ATTRIBUTE = "data-theme";
const DARK_SYSTEM = "(prefers-color-scheme: dark)";

export function applyTheme(root: HTMLElement, choice: ThemeChoice): void {
  root.setAttribute(THEME_ATTRIBUTE, choice);
}

/** Calls `follow` each time the colours of the page change: when the person picks a theme, or when the system switches
 *  between light and dark. Stops when the scope of the caller ends. */
export function onThemeChange(follow: () => void): void {
  const root = document.documentElement;
  const system = window.matchMedia(DARK_SYSTEM);
  const choices = new MutationObserver(follow);
  choices.observe(root, { attributes: true, attributeFilter: [THEME_ATTRIBUTE] });
  system.addEventListener("change", follow);
  onScopeDispose(() => {
    choices.disconnect();
    system.removeEventListener("change", follow);
  });
}
