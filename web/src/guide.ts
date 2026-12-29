/**
 * The steps and code of docs/guides/library.md, read from the page itself, so
 * that the site shows the code that scripts/check-docs.mjs runs.
 */
export const LANGUAGES = ["Node", "Go", "Java", "PHP", "Rust"] as const;
export type Language = (typeof LANGUAGES)[number];

/** `file` is the name to save the block as, where the page gives one. */
export type Block = { file: string | null; code: string };
export type Step = { title: string; common: Block[]; by: Partial<Record<Language, Block[]>> };

/** A numbered `##` heading is a step; `###` under it is a language. */
export function steps(page: string): Step[] {
  const found: Step[] = [];
  let step: Step | null = null;
  let blocks: Block[] | null = null;
  let file: string | null = null;
  const pattern = /^## (.*)$|^### (.*)$|^<!-- doc: file (\S+) -->$|^```\w*\n([\s\S]*?)\n```$/gm;
  for (const [, heading, language, name, code] of page.matchAll(pattern)) {
    if (heading !== undefined) {
      const title = /^\d+\. (.*)$/.exec(heading)?.[1];
      step = title ? { title, common: [], by: {} } : null;
      blocks = step?.common ?? null;
      if (step) found.push(step);
    } else if (language !== undefined) {
      blocks = step ? (step.by[language as Language] = []) : null;
    } else if (name !== undefined) {
      file = name;
    } else {
      blocks?.push({ file, code });
      file = null;
    }
  }
  return found;
}

/** The language of `#/library/go`; any other name gives the first. */
export function chosen(hash: string): Language {
  const name = hash.split("/")[2]?.toLowerCase();
  return LANGUAGES.find((language) => language.toLowerCase() === name) ?? LANGUAGES[0];
}
