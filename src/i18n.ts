import en from "./en.json";
import es from "./es.json";

const texts: Record<string, Record<string, string>> = { es, en };

export let lang = "en";

/** "" is the language of the system. */
export function setLang(choice: string) {
  localStorage.setItem("lang", choice);
  lang = choice in texts ? choice : navigator.language.startsWith("es") ? "es" : "en";
  document.documentElement.lang = lang;
}
setLang(localStorage.getItem("lang") ?? "");

/** "{name}" in a text takes the value of vars.name. */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  return (texts[lang]![key] ?? key).replace(/\{(\w+)\}/g, (_, name: string) => String(vars[name] ?? ""));
}
