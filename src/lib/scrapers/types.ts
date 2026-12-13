// Shapes crossing the bridge for local scrapers. Rust owns storage and row
// ranking; the worker owns script execution.

export interface ScraperInfo {
  repoUrl: string;
  id: string;
  name: string;
  description?: string | null;
  version?: string | null;
  author?: string | null;
  supportedTypes: string[];
  filename: string;
  scriptUrl: string;
  logo?: string | null;
  contentLanguage: string[];
  formats: string[];
  enabled: boolean;
  hasScript: boolean;
  /** "js" for Nuvio scrapers, "cloudstream" for JVM-engine plugins. */
  kind: string;
  /** Provider inside a combined imported file; null for single-provider files. */
  providerId?: string | null;
}

export interface ScraperRepoInfo {
  url: string;
  name: string;
  version?: string | null;
  scrapers: ScraperInfo[];
}

export interface ScraperHttpRequest {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: string | null;
}

export interface ScraperHttpResponse {
  status: number;
  statusText: string;
  url: string;
  headers: Record<string, string>;
  body: string;
}
