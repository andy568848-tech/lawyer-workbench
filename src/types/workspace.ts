export interface DossierFileInfo {
  name: string;
  ext: string;
  subfolder: string;
  relPath: string;
  absPath: string;
  size: number;
  mtime: string;
}

export interface CaseFilesResult {
  ok: boolean;
  caseDir: string;
  caseKey: string;
  files: DossierFileInfo[];
  indexedPages: number;
  pdfEngine: string;
}

export interface DossierHit {
  caseKey: string;
  relPath: string;
  absPath: string;
  fileName: string;
  subfolder: string;
  pageNum: number;
  snippet: string;
}

export interface IndexResult {
  ok: boolean;
  filesIndexed: number;
  pagesIndexed: number;
  pdfEngine: string;
}

export interface HealthReport {
  ok: boolean;
  integrity: string;
  data_dir: string;
  db_path: string;
  entity_counts: Record<string, number>;
  revision: number;
}

export interface ExportDocxPayload {
  title: string;
  content: string;
  header?: string;
  tableHeaders?: string[];
  tableRows?: string[][];
}
