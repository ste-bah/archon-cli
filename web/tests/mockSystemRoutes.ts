// System and session routes of the mocked web API: status, effective
// configuration and policy, the live feed snapshot, live agents and the auth
// session. Split out of mockApi.ts by route group; mockApi spreads these into
// its response table.
export function systemResponses(): Record<string, unknown> {
  return {
    "/api/status": {
      status: "ok",
      version: "1.2.8",
      web: {
        bindAddress: "127.0.0.1",
        port: 8421,
        authRequired: false,
        maxBodyBytes: 67108864,
        devMode: true,
        assetMode: "vite",
      },
      features: {
        chat: true,
        uploads: true,
        memoryLearning: true,
        worldModel: true,
        reasoningQuality: true,
        corpus: true,
        pipelines: true,
        metrics: true,
      },
      stores: [
        { name: "memory", status: "ready", detail: "~/.archon/memory" },
        { name: "world-model", status: "ready", detail: "~/.archon/world-model" },
      ],
    },
    "/api/config/effective": {
      web: {
        port: 8421,
        bindAddress: "127.0.0.1",
        openBrowser: false,
        maxBodyBytes: 67108864,
        authRequired: false,
        nonLoopbackBind: false,
      },
      frontendStack: {
        framework: "React 19",
        bundler: "Vite",
        generatedTypes: true,
        assetDelivery: "embedded",
      },
    },
    "/api/policy/effective": {
      web: {
        allowMutatingActions: false,
        allowFileUploads: true,
        allowPipelineControls: false,
        allowModelTrainingActions: false,
        allowCorpusOpenPaths: false,
      },
      subsystem: {
        allowBehaviorProposalActions: true,
        allowModelBehaviorChanges: false,
        allowPipelineControls: false,
        allowCorpusOpenPaths: false,
        allowFileUploads: true,
      },
      actionGate: "web policy AND subsystem policy",
      requiresConfirmation: ["pipeline controls", "training actions"],
    },
    "/api/live/snapshot": {
      events: [
        {
          cursor: 7,
          eventType: "web.live.snapshot",
          summary: "Snapshot loaded",
          createdAtMs: 1,
        },
      ],
      nextCursor: 8,
      compacted: false,
    },
    "/api/agents/live": {
      agents: [
        {
          id: "8c0f2a10-0000-4000-8000-000000000001",
          kind: "background",
          label: "8c0f2a10-0000-4000-8000-000000000001",
          status: "running",
          elapsedMs: 42000,
        },
        {
          id: "a1b2c3d4",
          kind: "task",
          label: "Index the corpus",
          status: "running",
          elapsedMs: 9000,
        },
      ],
      observedAtMs: 1,
      attached: true,
    },
    "/api/auth/session": {
      authenticated: true,
      authRequired: false,
      transport: "loopback",
      cookieMode: false,
      csrfRequired: false,
      serverSideLogoutSupported: false,
      logoutMessage: "No bearer token is required for this local web session.",
    },
  };
}
