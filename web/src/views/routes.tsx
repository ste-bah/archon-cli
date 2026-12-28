import { lazy, Suspense } from "react";
import { Route, Routes } from "react-router";
import { BoardPage } from "./BoardPage";
import { ChatPage } from "./ChatPage";
import { CognitivePage } from "./CognitivePage";
import { CorpusPage } from "./CorpusPage";
import { DashboardPage } from "./DashboardPage";
import { InspectionPage } from "./InspectionPage";
import { IngestPage } from "./IngestPage";
import { JepaPage } from "./JepaPage";
import { MemoryPage } from "./MemoryPage";
import { MetricsPage } from "./MetricsPage";
import { PipelinePage } from "./PipelinePage";
import { SettingsPage } from "./SettingsPage";
import { WorldPage } from "./WorldPage";
import type {
  ApiStatus,
  CognitiveWebSummary,
  CorpusSummary,
  EvidenceGraphSummary,
  EffectiveConfigSummary,
  EffectivePolicySummary,
  LearningSummary,
  MetricsSummary,
  PipelineSummary,
  SettingsSummary,
  WebAgentActivitySnapshot,
  WebLiveEvent,
  WebUploadPolicy,
  WebIngestSummary,
  WorkflowWebSummary,
  WorldInspectionSummary,
} from "../api/generated/web";
import type { LiveStatus } from "../api/useLiveEvents";
import { WorkflowPage } from "./WorkflowPage";

const EvidenceGraphPage = lazy(() =>
  import("./EvidenceGraphPage").then((module) => ({
    default: module.EvidenceGraphPage,
  })),
);

// Lazy for the same reason as the graph renderer: xterm.js and its stylesheet
// are dead weight in every session that never opens the pane, and most do not
// — the route only exists when policy explicitly turns it on.
const TerminalPage = lazy(() =>
  import("./TerminalPage").then((module) => ({ default: module.TerminalPage })),
);

// The page view carries PDF.js, the largest dependency in the bundle; loaded on
// first visit, as SourcePreview loads the viewer, so first paint does not pay for it.
const PdfPage = lazy(() =>
  import("./corpus/PdfPage").then((module) => ({ default: module.PdfPage })),
);

interface WorkbenchRoutesProps {
  status?: ApiStatus;
  config?: EffectiveConfigSummary;
  policy?: EffectivePolicySummary;
  liveCount?: number;
  liveEvents?: WebLiveEvent[];
  liveStatus?: LiveStatus;
  agents?: WebAgentActivitySnapshot;
  authRequired?: boolean;
  uploadsEnabled?: boolean;
  uploadPolicy?: WebUploadPolicy;
  corpus?: CorpusSummary;
  ingest?: WebIngestSummary;
  learning?: LearningSummary;
  cognitive?: CognitiveWebSummary;
  world?: WorldInspectionSummary;
  pipelines?: PipelineSummary;
  workflows?: WorkflowWebSummary;
  metrics?: MetricsSummary;
  evidence?: EvidenceGraphSummary;
  settings?: SettingsSummary;
  theme: "dark" | "light";
  onThemeToggle: () => void;
}

export function WorkbenchRoutes(props: WorkbenchRoutesProps) {
  return (
    <Routes>
      <Route path="/" element={<DashboardPage {...props} />} />
      <Route path="/chat" element={<ChatPage uploadPolicy={props.uploadPolicy} />} />
      {/* Takes no props: the board is read from the memory database by its own
          polled queries rather than from the shell's summary fetches, so it
          works the same whether the server is attached or standalone. */}
      <Route path="/board" element={<BoardPage />} />
      <Route
        path="/terminal"
        element={
          <Suspense fallback={<p className="terminal-page__note">Loading terminal…</p>}>
            <TerminalPage />
          </Suspense>
        }
      />
      <Route path="/corpus" element={<CorpusPage corpus={props.corpus} />} />
      <Route
        path="/corpus/pdf"
        element={
          <Suspense fallback={<p className="summary">Loading PDF viewer…</p>}>
            <PdfPage />
          </Suspense>
        }
      />
      <Route
        path="/ingest"
        element={
          <IngestPage
            ingest={props.ingest}
            policy={props.policy}
            uploadPolicy={props.uploadPolicy}
          />
        }
      />
      <Route
        path="/memory"
        element={<MemoryPage learning={props.learning} />}
      />
      <Route
        path="/cognitive"
        element={<CognitivePage cognitive={props.cognitive} />}
      />
      <Route
        path="/world"
        element={<WorldPage world={props.world} />}
      />
      <Route
        path="/jepa"
        element={<JepaPage world={props.world} />}
      />
      <Route
        path="/pipelines"
        element={<PipelinePage pipelines={props.pipelines} />}
      />
      <Route
        path="/workflows"
        element={<WorkflowPage workflows={props.workflows} />}
      />
      <Route
        path="/metrics"
        element={<MetricsPage metrics={props.metrics} liveCount={props.liveCount} />}
      />
      <Route
        path="/settings"
        element={
          <SettingsPage
            settings={props.settings}
            authRequired={props.authRequired}
            uploadsEnabled={props.uploadsEnabled}
            theme={props.theme}
            onThemeToggle={props.onThemeToggle}
          />
        }
      />
      <Route
        path="/evidence"
        element={
          <Suspense
            fallback={
              <InspectionPage
                eyebrow="Graph"
                title="Evidence graph"
                summary="Loading the graph renderer for the evidence relationship view."
                facts={[fact("Renderer", "loading")]}
                rows={[]}
              />
            }
          >
            <EvidenceGraphPage graph={props.evidence} />
          </Suspense>
        }
      />
    </Routes>
  );
}

function fact(label: string, value?: string | number, tone?: "good" | "warn" | "muted") {
  return { label, value: value === undefined ? "loading" : String(value), tone };
}
