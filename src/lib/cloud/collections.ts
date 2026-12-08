import {
  cloudMediaKey,
  cloudMediaProgress,
  isCloudMediaWatched,
  type CloudMedia,
} from "./types";

/**
 * Smart collections and pins for the Cloud library. Everything here is pure:
 * views own the React state, and persistence goes through the read/write
 * helpers so stored JSON is always validated and capped.
 */

export type CloudCollectionField =
  | "title"
  | "mediaType"
  | "year"
  | "seasonNumber"
  | "episodeNumber"
  | "watched"
  | "progressPercent"
  | "fileSizeBytes";

export type CloudCollectionOperator =
  | "contains"
  | "equals"
  | "notEquals"
  | "gt"
  | "lt"
  | "gte"
  | "lte";

export interface CloudCollectionRule {
  field: CloudCollectionField;
  operator: CloudCollectionOperator;
  /** Stored as text; matching coerces it to the field's kind. */
  value: string;
}

export interface CloudCollection {
  id: string;
  name: string;
  rules: CloudCollectionRule[];
  createdAt: number;
}

export interface CloudCollectionOption {
  value: string;
  label: string;
}

export interface CloudCollectionFieldSpec {
  field: CloudCollectionField;
  label: string;
  kind: "text" | "number" | "enum" | "boolean";
  operators: CloudCollectionOperator[];
  options?: CloudCollectionOption[];
  placeholder?: string;
}

const TEXT_OPS: CloudCollectionOperator[] = ["contains", "equals", "notEquals"];
const NUMBER_OPS: CloudCollectionOperator[] = ["equals", "notEquals", "gt", "lt", "gte", "lte"];
const CHOICE_OPS: CloudCollectionOperator[] = ["equals", "notEquals"];

/**
 * The CloudMedia fields a rule can target. Genre and archive format are left
 * out because CloudMedia does not carry them.
 */
export const CLOUD_COLLECTION_FIELDS: readonly CloudCollectionFieldSpec[] = [
  { field: "title", label: "Title", kind: "text", operators: TEXT_OPS, placeholder: "e.g. Dune" },
  {
    field: "mediaType",
    label: "Type",
    kind: "enum",
    operators: CHOICE_OPS,
    options: [
      { value: "movie", label: "Movie" },
      { value: "tvshow", label: "Series" },
      { value: "tvepisode", label: "Episode" },
    ],
  },
  { field: "year", label: "Year", kind: "number", operators: NUMBER_OPS, placeholder: "2024" },
  { field: "seasonNumber", label: "Season", kind: "number", operators: NUMBER_OPS, placeholder: "1" },
  { field: "episodeNumber", label: "Episode", kind: "number", operators: NUMBER_OPS, placeholder: "1" },
  {
    field: "watched",
    label: "Watched",
    kind: "boolean",
    operators: CHOICE_OPS,
    options: [
      { value: "true", label: "Watched" },
      { value: "false", label: "Unwatched" },
    ],
  },
  {
    field: "progressPercent",
    label: "Progress %",
    kind: "number",
    operators: NUMBER_OPS,
    placeholder: "0-100",
  },
  {
    field: "fileSizeBytes",
    label: "File size (bytes)",
    kind: "number",
    operators: NUMBER_OPS,
    placeholder: "e.g. 1073741824",
  },
];

const FIELD_MAP = new Map<CloudCollectionField, CloudCollectionFieldSpec>(
  CLOUD_COLLECTION_FIELDS.map((spec) => [spec.field, spec]),
);

const OPERATORS = new Set<CloudCollectionOperator>([
  "contains",
  "equals",
  "notEquals",
  "gt",
  "lt",
  "gte",
  "lte",
]);

export const OPERATOR_LABELS: Record<CloudCollectionOperator, string> = {
  contains: "contains",
  equals: "is",
  notEquals: "is not",
  gt: ">",
  lt: "<",
  gte: "≥",
  lte: "≤",
};

export function isCollectionField(value: unknown): value is CloudCollectionField {
  return typeof value === "string" && FIELD_MAP.has(value as CloudCollectionField);
}

export function isCollectionOperator(value: unknown): value is CloudCollectionOperator {
  return typeof value === "string" && OPERATORS.has(value as CloudCollectionOperator);
}

export function collectionFieldSpec(field: CloudCollectionField): CloudCollectionFieldSpec {
  return FIELD_MAP.get(field) ?? CLOUD_COLLECTION_FIELDS[0];
}

export function defaultCollectionRule(field: CloudCollectionField = "title"): CloudCollectionRule {
  const spec = collectionFieldSpec(field);
  return {
    field,
    operator: spec.operators[0],
    value: spec.options?.[0]?.value ?? "",
  };
}

/** A rule moved to a new field, reset to that field's first operator and value. */
export function retargetCollectionRule(
  _rule: CloudCollectionRule,
  field: CloudCollectionField,
): CloudCollectionRule {
  return defaultCollectionRule(field);
}

function ruleFieldValue(
  media: CloudMedia,
  field: CloudCollectionField,
): string | number | boolean | undefined {
  switch (field) {
    case "title":
      return media.title;
    case "mediaType":
      return media.mediaType;
    case "year":
      return media.year ?? undefined;
    case "seasonNumber":
      return media.seasonNumber ?? undefined;
    case "episodeNumber":
      return media.episodeNumber ?? undefined;
    case "watched":
      return isCloudMediaWatched(media);
    case "progressPercent":
      return cloudMediaProgress(media);
    case "fileSizeBytes":
      return media.fileSizeBytes ?? undefined;
    default:
      return undefined;
  }
}

function valuesEqual(kind: CloudCollectionFieldSpec["kind"], actual: unknown, wanted: string): boolean {
  if (kind === "number") {
    const a = Number(actual);
    const b = Number(wanted);
    return Number.isFinite(a) && Number.isFinite(b) && a === b;
  }
  if (kind === "boolean") return String(actual) === String(wanted === "true");
  return String(actual).trim().toLowerCase() === wanted.trim().toLowerCase();
}

/** One rule against one title. A missing field never matches, like SlasshyVault. */
export function matchCollectionRule(media: CloudMedia, rule: CloudCollectionRule): boolean {
  const actual = ruleFieldValue(media, rule.field);
  if (actual === undefined || actual === null) return false;
  const kind = collectionFieldSpec(rule.field).kind;

  switch (rule.operator) {
    case "contains":
      return String(actual).toLowerCase().includes(rule.value.trim().toLowerCase());
    case "equals":
      return valuesEqual(kind, actual, rule.value);
    case "notEquals":
      return !valuesEqual(kind, actual, rule.value);
    case "gt":
    case "lt":
    case "gte":
    case "lte": {
      const a = Number(actual);
      const b = Number(rule.value);
      if (!Number.isFinite(a) || !Number.isFinite(b)) return false;
      if (rule.operator === "gt") return a > b;
      if (rule.operator === "lt") return a < b;
      if (rule.operator === "gte") return a >= b;
      return a <= b;
    }
    default:
      return false;
  }
}

/** All rules must match (AND). An empty rule list matches everything. */
export function matchCollectionRules(media: CloudMedia, rules: readonly CloudCollectionRule[]): boolean {
  return rules.every((rule) => matchCollectionRule(media, rule));
}

/** A short human summary of one rule, for collection rows. */
export function collectionRuleSummary(rule: CloudCollectionRule): string {
  const spec = collectionFieldSpec(rule.field);
  const value =
    spec.options?.find((option) => option.value === rule.value)?.label ?? rule.value;
  return `${spec.label} ${OPERATOR_LABELS[rule.operator]} ${value || "…"}`;
}

export function newCollectionId(): string {
  return `col-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

// --- Storage ---------------------------------------------------------------

export const COLLECTIONS_STORAGE_KEY = "duvy.cloud.collections.v1";
export const PINS_STORAGE_KEY = "duvy.cloud.pins.v1";
export const MAX_COLLECTIONS = 100;
export const MAX_PINS = 500;
export const MAX_RULES_PER_COLLECTION = 20;
const MAX_NAME_LENGTH = 80;
const MAX_RULE_VALUE_LENGTH = 200;

function localStorageOrNull(): Storage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

function normalizeRule(value: unknown): CloudCollectionRule | null {
  if (!value || typeof value !== "object") return null;
  const raw = value as Record<string, unknown>;
  if (!isCollectionField(raw.field) || !isCollectionOperator(raw.operator)) return null;
  const spec = collectionFieldSpec(raw.field);
  const operator = spec.operators.includes(raw.operator) ? raw.operator : spec.operators[0];
  const text =
    typeof raw.value === "string"
      ? raw.value
      : typeof raw.value === "number" || typeof raw.value === "boolean"
        ? String(raw.value)
        : "";
  return { field: raw.field, operator, value: text.slice(0, MAX_RULE_VALUE_LENGTH) };
}

function normalizeCollection(value: unknown): CloudCollection | null {
  if (!value || typeof value !== "object") return null;
  const raw = value as Record<string, unknown>;
  if (typeof raw.id !== "string" || !raw.id.trim()) return null;
  if (typeof raw.name !== "string") return null;
  const rules = Array.isArray(raw.rules)
    ? raw.rules
        .map(normalizeRule)
        .filter((rule): rule is CloudCollectionRule => rule !== null)
        .slice(0, MAX_RULES_PER_COLLECTION)
    : [];
  const createdAt = typeof raw.createdAt === "number" && Number.isFinite(raw.createdAt)
    ? raw.createdAt
    : Date.now();
  return {
    id: raw.id.slice(0, 120),
    name: raw.name.trim().slice(0, MAX_NAME_LENGTH) || "Untitled collection",
    rules,
    createdAt,
  };
}

/** Reads saved collections; bad JSON or a bad shape yields an empty list. */
export function readCollections(): CloudCollection[] {
  const storage = localStorageOrNull();
  if (!storage) return [];
  let raw: string | null;
  try {
    raw = storage.getItem(COLLECTIONS_STORAGE_KEY);
  } catch {
    return [];
  }
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    const out: CloudCollection[] = [];
    for (const entry of parsed) {
      const collection = normalizeCollection(entry);
      if (collection) out.push(collection);
      if (out.length >= MAX_COLLECTIONS) break;
    }
    return out;
  } catch {
    return [];
  }
}

export function writeCollections(collections: readonly CloudCollection[]): void {
  const storage = localStorageOrNull();
  if (!storage) return;
  try {
    storage.setItem(
      COLLECTIONS_STORAGE_KEY,
      JSON.stringify(collections.slice(0, MAX_COLLECTIONS)),
    );
  } catch {
    // Quota or a locked-down storage: the in-memory list still works this session.
  }
}

/** Reads saved pin keys (`<mediaType>:<id>`), de-duplicated and capped. */
export function readPins(): string[] {
  const storage = localStorageOrNull();
  if (!storage) return [];
  let raw: string | null;
  try {
    raw = storage.getItem(PINS_STORAGE_KEY);
  } catch {
    return [];
  }
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    const seen = new Set<string>();
    for (const entry of parsed) {
      if (typeof entry !== "string") continue;
      const key = entry.trim();
      if (!key || seen.has(key)) continue;
      seen.add(key);
      if (seen.size >= MAX_PINS) break;
    }
    return [...seen];
  } catch {
    return [];
  }
}

export function writePins(pins: readonly string[]): void {
  const storage = localStorageOrNull();
  if (!storage) return;
  try {
    storage.setItem(PINS_STORAGE_KEY, JSON.stringify(pins.slice(0, MAX_PINS)));
  } catch {
    // See writeCollections.
  }
}

/** The next pin list after toggling `key`; at the cap the oldest pin drops. */
export function togglePin(pins: readonly string[], key: string): string[] {
  const next = [...pins];
  const index = next.indexOf(key);
  if (index >= 0) {
    next.splice(index, 1);
    return next;
  }
  if (next.length >= MAX_PINS) next.shift();
  next.push(key);
  return next;
}

/** Stable sort that keeps every pinned title ahead of the rest. */
export function sortPinnedFirst<T extends Pick<CloudMedia, "id" | "mediaType">>(
  items: readonly T[],
  pins: ReadonlySet<string>,
): T[] {
  return [...items].sort((a, b) => {
    const aPinned = pins.has(cloudMediaKey(a)) ? 1 : 0;
    const bPinned = pins.has(cloudMediaKey(b)) ? 1 : 0;
    return bPinned - aPinned;
  });
}
