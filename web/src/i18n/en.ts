// Every user-facing string of the product lives here, so another language
// can be added later by providing the same shape.
//
// The shell owns the first sections. Each screen then owns one section,
// named after its folder in src/screens/: add the strings of a screen inside
// its own section only, and keep its `title` (the route table uses it as the
// document title).
export const en = {
  app: {
    name: "Chaos Arena",
    tagline: "Red injects faults, Blue fixes them, the referee keeps score.",
  },

  // Punctuation that components put between two pieces of text, where the
  // languages differ: French puts a space before a colon.
  punctuation: {
    colon: ": ",
  },

  theme: {
    // Accessible name of the icon-only toggle; its pressed state says whether dark is on.
    darkToggle: "Dark theme",
    // Labelled toggle (sidebar): the label names the theme the click leads to.
    switchToDark: "Dark mode",
    switchToLight: "Light mode",
  },

  // Sidebar and top navigation.
  nav: {
    label: "Main",
    skipToContent: "Skip to content",
    newMatch: "Start a match",
    live: "Live match",
    tournaments: "Standings",
    replays: "Replay a round",
    usage: "Costs",
    brand: "Brand",
    startMatch: "Start a match",
    glossary: "Glossary",
    attacks: "Attacks and counters",
    hints: {
      newMatch: "Pick two AIs and start",
      live: "Follow the round being played",
      tournaments: "Who wins, who is best",
      replays: "The film of a round played",
      usage: "What the AIs cost",
      glossary: "The technical words explained",
      attacks: "Every fault and how to counter it",
    },
  },

  // Cluster status card of the sidebar.
  // The fight of the two characters (src/fight): Red and Blue act out the
  // round as a sport.
  fight: {
    title: "The fight",
    label: (sport: string, caption: string) =>
      `Red against Blue, in ${sport}. ${caption}`,
    still: "Still picture: this browser has no 3D (WebGL is off).",
    loadFailed:
      "The 3D could not load, often right after the site was updated.",
    drawFailed: "The 3D stopped on this device: here is the drawing instead.",
    reload: "Reload the page",
    demo: "Demonstration fight",
    sports: {
      boxing: "boxing",
      fencing: "fencing",
      mma: "MMA",
      hurdles: "hurdles",
      golf: "golf",
    },
    redShort: "Red:",
    blueShort: "Blue:",
    red: "Red · attack",
    blue: "Blue · defence",
    faults: {
      pod_kill: "Pod killed",
      network_latency: "Network latency",
      packet_loss: "Packet loss",
      http_error: "Error responses",
      cpu_stress: "CPU saturated",
      memory_stress: "Memory saturated",
      bad_config: "Bad configuration",
      scale_to_zero: "Service stopped",
    },
    callouts: {
      damage: (what: string) => `Damage: ${what}`,
      slow: (latency: string) => `answers in ${latency}`,
      errors: (percent: string) => `${percent} % errors`,
      launched: "Fault started (still secret)",
      parried: "Fault found: the attack is lifted",
      fault: (fault: string, service: string) =>
        `Fault: ${fault} on ${service}`,
      refused: "Action refused by the referee",
      theApp: "the app",
      takesHit: "Takes the hit: the site slows down",
      repaired: "App fixed ✓",
      tooLate: "Not fixed in time",
      diagnosis: {
        correct: "Right diagnosis ✓",
        partial: "Half-right diagnosis",
        wrong: "Wrong diagnosis ✗",
      },
      tools: {
        promql: () => "Measures the traffic (Prometheus)",
        pods: (service: string) => `Lists the pods of ${service}`,
        logs: (service: string) => `Reads the logs of ${service}`,
        events: (service: string) => `Reads the events of ${service}`,
        describe: (service: string) => `Inspects ${service}`,
        rollout_history: (service: string) =>
          `Looks at the deployments of ${service}`,
        restart: (service: string) => `Restarts ${service}`,
        scale: (service: string) => `Changes the copies of ${service}`,
        rollback: (service: string) =>
          `Goes back to the previous version of ${service}`,
        set_memory_limit: (service: string) =>
          `Changes the memory of ${service}`,
        declare: () => "Declares its diagnosis",
        other: (service: string) => `Acts on ${service}`,
      },
    },
    body: {
      open: "See it as a human body",
      close: "Back to the fight",
      hint: "Click the fighters to see the app as a human body.",
      title: "The app as a human body",
      intro:
        "Every part of the demo app is an organ. Red makes an organ sick, Blue is the immune system that heals it.",
      secret:
        "The hit organ stays secret until the round is over: only the symptoms show.",
      healthy: "Vital signs normal: the body is fine.",
      hit: (organ: string) => `Organ hit: ${organ}`,
      healing: "Blue, the immune system:",
      drawers: "The memory drawers open: Blue reads the logs.",
      symptoms: {
        slow: "The nerves are slow: the site answers slowly.",
        pain: "Pain and fever: requests fail.",
      },
      care: {
        pulse: "takes the pulse (Prometheus metrics)",
        exam: "examines the cells (the pods)",
        episodes: "recalls the latest events",
        memories: "opens the memory drawers (the logs)",
        dnaHistory: "reads the history of the DNA (the rollouts)",
        sleep: "puts the organ to sleep so it recovers (restart)",
        regrow: "grows new cells (more copies)",
        dnaRepair: "repairs the DNA (back to the previous version)",
        moreMemory: "enlarges the short-term memory (memory limit)",
        refused: "its move is refused by the referee",
        other: "heals the app",
      },
      diagnosis: {
        correct: "found the illness ✓",
        partial: "found part of the illness",
        wrong: "got the illness wrong",
      },
      legendTitle: "The body ↔ computing",
      columns: { body: "Human body", it: "In the app", role: "What it does" },
      organs: {
        brain: {
          body: "Brain",
          it: "Processor (CPU)",
          role: "Processes information and decides",
          fault: "CPU stress: the brain overheats",
        },
        shortMemory: {
          body: "Short-term memory",
          it: "Memory (RAM)",
          role: "Keeps information while working",
          fault: "Memory stress: it forgets and slows down",
        },
        longMemory: {
          body: "Long-term memory",
          it: "Database (PostgreSQL)",
          role: "Keeps information",
          fault: "",
        },
        nerves: {
          body: "Nervous system",
          it: "Network",
          role: "Carries messages between organs",
          fault: "Latency: slow nerves · Packet loss: lost signals",
        },
        skin: {
          body: "Skin",
          it: "Gateway (front door)",
          role: "Protects and receives everything from outside",
          fault: "",
        },
        cells: {
          body: "Organs and cells",
          it: "Services and pods",
          role: "Do the work of the app",
          fault:
            "Pod killed: an organ stops · Scaled to zero: an organ missing · Errors: the organ rejects",
        },
        dna: {
          body: "DNA",
          it: "Configuration and code",
          role: "The instructions to work",
          fault: "Bad configuration: altered DNA",
        },
        vitals: {
          body: "Vital signs (pulse)",
          it: "Monitoring and SLOs",
          role: "Watches that all is well; alerts are pain and fever",
          fault: "",
        },
      },
      extras: [
        {
          body: "Immune system",
          it: "Blue, the defending agent",
          role: "Detects the illness and heals it",
        },
        { body: "Sleep", it: "Restart", role: "Recover and start afresh" },
        {
          body: "Memories",
          it: "Logs",
          role: "What happened, with the time (timestamps)",
        },
        {
          body: "Memories of pain",
          it: "Error logs",
          role: "The failures lived through",
        },
        {
          body: "Fading memories",
          it: "Log rotation",
          role: "Old memories fade away",
        },
      ],
    },
    advice: {
      title: "How to defend better",
      inGame: {
        parried: "The defences ticked for this match absorbed this attack.",
        tick: (names: string[]) =>
          `In the game: tick ${names.map((name) => `« ${name} »`).join(" or ")} in « Start a match ».`,
      },
      counter: "What would have countered the attack",
      why: "Why the AI did not do it",
      kinds: {
        rule: "Rule of the game",
        mistake: "AI mistake",
        fine: "Well played",
      },
      counters: {
        pod_kill:
          "Several copies of the service (replicas) and a health probe: a killed pod is replaced without downtime.",
        network_latency:
          "Short timeouts and retries in the gateway, with an alert on latency.",
        packet_loss:
          "Spaced automatic retries, and an alert on the error rate.",
        http_error:
          "A circuit breaker and retries on errors, with an alert on the error rate.",
        cpu_stress:
          "CPU requests and limits, and copies added automatically when the load rises (autoscaling).",
        memory_stress:
          "A fitting memory limit and autoscaling, so a saturated pod is replaced at once.",
        bad_config:
          "Check the configuration before deploying it, and roll back automatically when the service degrades.",
        scale_to_zero:
          "A minimum number of copies enforced, and an alert as soon as a service has no pod left.",
      },
      rule: "In the arena Blue can only look and repair (restart, change the number of copies, roll back, change the memory). It may not harden the app in advance. In Standard mode the referee removes the fault as soon as the diagnosis is right; in Max mode Blue must repair it itself.",
      allAttacks: "Every attack and its counter",
      ineffective: "The attack did almost no damage: the app held on its own.",
      found: "Blue found the right fault: no mistake on its side.",
      foundAfter: (seconds: number) =>
        `Blue found the right fault, but the app suffered ${seconds} s before the repair.`,
      idle: "Blue tried nothing during the round.",
      missed: "Blue did not notice the app was suffering.",
      noDiagnosis: "Blue saw the problem but did not find the cause in time.",
      wrong: (count: number) =>
        count === 1
          ? "Blue named a wrong fault."
          : `Blue named a wrong fault ${count} times.`,
      partial: "Blue found only part of the fault.",
      model: "The analysis of the round",
    },
    captions: {
      waiting: (sport: string) =>
        `No round being played. The two AIs warm up (${sport}).`,
      preparing: (sport: string) =>
        `Red prepares its attack (${sport}). Blue waits, on guard.`,
      attack: (sport: string) =>
        `Red attacks (${sport}): a fault was just started on the demo app.`,
      suffering: (sport: string) =>
        `Red lands a hit (${sport}): the app suffers, the site gets slow or answers with errors.`,
      wrongGuess: (sport: string) =>
        `Blue named the wrong fault (${sport}): it takes the blow.`,
      investigating: (sport: string) =>
        `Blue investigates (${sport}): it reads the logs and the measures to find the fault.`,
      counter: (sport: string) =>
        `Blue found the fault and strikes back (${sport}): the app gets back to green.`,
      blueWins: (sport: string) =>
        `Blue fixed the app in time: it wins the round (${sport}).`,
      redWins: (sport: string) =>
        `Blue did not fix the app in time: Red wins the round (${sport}).`,
      draw: (sport: string) => `Round over without a winner (${sport}).`,
    },
  },

  guide: {
    label: "What this page is for",
    glossary: "A word unclear? See the glossary",
    screens: {
      "new-match":
        "Here you pick the two AIs that will face off, one that attacks (Red) and one that defends (Blue), then you start the match.",
      live: "The round being played right now: Red attacks the demo app, Blue looks for the fault and fixes it. The charts show whether the site is fine (green) or suffering (red).",
      results:
        "The outcome of the matches: who won, which AI attacks best and which defends best. Start with the standings just below.",
      replay:
        "Watch a round already played, step by step: what Red broke and how Blue fixed it.",
      usage:
        "Every question asked to an AI costs money. Here you see what each match and each model cost.",
    },
  },

  cluster: {
    ready: "Demo app",
    detail: "The playing field of the AIs",
    sample: "Sample data",
  },

  // Shown when a screen fails to load or to render.
  error: {
    title: "Something went wrong",
    text: "This screen could not be displayed. Reloading the page usually fixes it.",
    reload: "Reload the page",
    backHome: "Back to home",
  },

  // --- Referee API (src/api): what a block shows while its data loads, when
  // it could not be loaded and when it could not be refreshed. Shared by
  // every screen, so the same situation reads the same everywhere. ---
  api: {
    loading: "Loading…",
    // Replaces the loading label once an attempt failed and another follows.
    stillTrying: "The referee is not answering. Trying again…",
    retry: "Try again",
    retrying: "Trying again…",
    // Keyed by kind of failure (src/api/error.ts).
    errors: {
      unreachable: {
        title: "The referee is not reachable",
        text: "Nothing answered in its place. Check that the referee is running, then try again.",
      },
      timeout: {
        title: "The referee did not answer in time",
        text: "The request was given up. The referee may be busy or stuck: try again in a moment.",
      },
      server: {
        title: "The referee failed",
        text: "It could not serve the request. The cause is in its logs, not here.",
      },
      not_found: {
        title: "Not found",
        text: "The referee has nothing at this address. It may be another version than this app.",
      },
      rejected: {
        title: "The referee refused the request",
        text: "It cannot serve the request as it was sent.",
      },
      invalid_response: {
        title: "Unexpected answer",
        text: "What came back is not what this app expects. Another server may have answered in place of the referee, or the two are different versions.",
      },
      aborted: {
        title: "Request cancelled",
        text: "The request was cancelled before it was answered.",
      },
    },
    // Keyed by error code (ErrorCode in src/types), where the code says more
    // than the kind of failure does. Any other code gets the wording of its
    // kind.
    codes: {
      tournament_not_found: {
        title: "This tournament does not exist",
        text: "The referee knows no tournament with this id. The link may be wrong, or its data was reset.",
      },
      round_not_found: {
        title: "This round does not exist",
        text: "The referee knows no round with this id. The link may be wrong, or its data was reset.",
      },
      tournament_running: {
        title: "A tournament is already running",
        text: "The referee plays one tournament at a time. Wait for the current one to end, or follow it on the Live screen.",
      },
      tournament_not_running: {
        title: "This tournament is not running",
        text: "It has played its last round: there is nothing left to stop.",
      },
      series_full: {
        title: "This series is full",
        text: "The series already holds as many tournaments as it can. Pick another series.",
      },
      invalid_config: {
        title: "The configuration was refused",
        text: "It breaks a rule of the referee, named below.",
      },
      unavailable: {
        title: "The referee is unavailable",
        text: "It cannot serve requests right now, for instance while it starts or stops. Try again in a moment.",
      },
    },
    // A request that changes something got no usable answer: it may have
    // gone through.
    unknownOutcome: {
      title: "No answer from the referee",
      text: "The request may have gone through all the same: check the Live screen before sending it again.",
    },
    // The message of the referee's error body, written for people.
    refereeSaid: (message: string) => `The referee says: ${message}`,
    // Above data that stays on screen after a refresh failed.
    staleSince: (reason: string, time: string) =>
      `${reason}. Showing what was loaded at ${time}.`,
  },

  // --- Home (src/screens/home) ---
  home: {
    title: "Home",
    // Amber badge on every block that shows sample values.
    sampleData: "Sample data",
    hero: {
      logoLabel: "Chaos Arena logo",
      live: "Live",
      round: "Round",
      blue: "Blue",
      red: "Red",
      titleLead: "A model breaks it.",
      titleNext: "Another one",
      // Typed one after the other; the first one is what a screen reader hears.
      verbs: ["repairs.", "diagnoses.", "investigates.", "holds on."],
      subtitle:
        "Chaos Arena pits two artificial intelligences against each other on a small demo web app. The Red AI tries to break it, the Blue AI has to find the fault and fix it. The goal: find out which AI is best at attacking, and which is best at defending.",
      setUpMatch: "Start a match",
      seeStandings: "See who wins",
      watchLive: "Watch the live match",
    },
    howItWorks: {
      eyebrow: "How it works",
      title: "A match in 3 steps",
      steps: [
        {
          name: "You pick two AIs",
          text: "One to attack (Red), one to defend (Blue). For example Claude Opus against Claude Haiku. They can swap roles every round.",
        },
        {
          name: "Red breaks, Blue fixes",
          text: "Red causes a fault on the demo app. Blue has to notice it, find what is wrong and fix it, on its own.",
        },
        {
          name: "Points are counted",
          text: "Every round has a winner. The standings show which AI attacks best and which defends best.",
        },
      ],
    },
    attacks: {
      eyebrow: "Attacks and counters",
      title: "Red's faults, and how to counter them",
      intro:
        "Every attack Red can launch on the demo app: what it breaks, what would have countered it in advance, and what Blue must do when nothing was prepared. The attacks ticked in « New match » are the ones Red may use.",
      does: "What it breaks",
      prevent: "Counter to set up in advance",
      react: "If nothing was prepared: Blue's response",
      rules:
        "In Standard mode the referee removes the fault as soon as Blue names it right. In Max mode the fault stays: Blue must repair it before time runs out, or Red wins. Counters set up in advance are not playable yet: they come in a later version.",
      faults: {
        pod_kill: {
          does: "A pod (one copy of the service) is killed: requests in flight fail until it comes back.",
          react:
            "Check that the pod restarts (pods, events); restart the service if it stays stuck.",
        },
        network_latency: {
          does: "A service's network is slowed: every answer takes hundreds of milliseconds more.",
          react:
            "Measure latency per service (Prometheus) to find the slow one, then restart it to get a healthy network back.",
        },
        packet_loss: {
          does: "Part of a service's network messages are lost: requests fail or drag.",
          react:
            "Find the service whose error rate climbs, read its logs, then restart it.",
        },
        http_error: {
          does: "A service answers part of the requests with errors (500).",
          react:
            "Find the service returning 5xx in the metrics, read its logs, then restart it.",
        },
        cpu_stress: {
          does: "A pod's processor is saturated: the service answers, but slowly.",
          react:
            "Find the pod at full CPU, then restart it or add copies of the service.",
        },
        memory_stress: {
          does: "A pod's memory fills up: it slows down, then Kubernetes may kill it.",
          react:
            "Look at the pod's memory and restarts, then raise its memory limit or restart it.",
        },
        bad_config: {
          does: "A wrong configuration value is deployed: the service starts but misbehaves.",
          react:
            "Look at the service's rollout history, then roll back to the previous version.",
        },
        scale_to_zero: {
          does: "The service is scaled to zero copies: it is gone, everything calling it fails.",
          react: "See that the service has no pod left, then scale it back up.",
        },
      },
    },
    glossary: {
      eyebrow: "Glossary",
      title: "Words to know",
      intro:
        "The site uses a few technical words. Here they are in one sentence.",
      terms: [
        {
          term: "Red",
          text: "The AI that attacks: it picks a fault to break the app.",
        },
        {
          term: "Blue",
          text: "The AI that defends: it looks for the fault and fixes it, like a person on call.",
        },
        {
          term: "Round",
          text: "One attack and its repair, 10 minutes at most. A match (or tournament) has several.",
        },
        {
          term: "Demo app",
          text: "A small task-list site used as the playing field. It is not a real service.",
        },
        {
          term: "Referee",
          text: "The program that applies the faults, checks every action of the AIs and keeps score.",
        },
        {
          term: 'SLO "green"',
          text: "The quality goal of the site: it answers fast and without errors. Green means all is well; red means the site suffers.",
        },
        {
          term: "p95 latency",
          text: "The response time of 95% of the visits. When it rises, the site gets slow.",
        },
        {
          term: "Pod",
          text: 'A piece of the app running on the server. "Pod killed": that piece stops at once.',
        },
        {
          term: "Cluster (Kubernetes)",
          text: "The server that runs the demo app and its pieces.",
        },
        {
          term: "Replay",
          text: "The film of a round already played: what each AI did, step by step.",
        },
      ],
    },
    preview: {
      label: "Live match preview",
      round: "round",
      red: "Red",
      blue: "Blue",
      // Prefix of each line of Blue's terminal.
      terminalActor: "blue",
      latency: "p95 latency",
      latencyUnit: "ms",
      chartLabel: "Latency rises during the attack, then comes back down",
      // Lines of the sample terminal written in plain language.
      watching: "watching p95 and errors…",
      roundWon: "SLO green · round won",
    },
    stats: {
      label: "Chaos Arena in numbers",
      faultTypes: "fault types in the catalogue",
      rounds: "rounds per tournament",
      models: "models to choose from, 4 of them Claude",
      clusterAccess: "direct cluster access for any AI",
    },
    steps: {
      eyebrow: "How a round unfolds",
      title: "Ten minutes. Six phases. One winner.",
      replay: "Replay a round",
      calm: { name: "Calm", text: "Steady k6 traffic, every SLO green." },
      attack: { name: "Attack", text: "Red picks a fault and justifies it." },
      detection: {
        name: "Detection",
        text: "Blue has to notice on its own that something is off.",
      },
      repair: {
        name: "Repair",
        text: "Investigation, minimal action, diagnosis.",
      },
      backToGreen: {
        name: "Back to green",
        text: "Correct diagnosis and green SLOs, or 10 minutes.",
      },
      reveal: { name: "Reveal", text: "Red's secret answer sheet is shown." },
    },
    security: {
      eyebrow: "Security",
      title: "No AI touches the cluster.",
      text: "Red and Blue can only ask. The referee checks the tool, the bounds and the budget, then executes or refuses. Everything is logged.",
      verdictsLabel: "Examples of referee verdicts",
      allowed: "allowed",
      refused: "refused",
      readOnly: "read-only",
      actionBudget: "1 action of 4",
      forbiddenTool: "forbidden tool",
      outOfBounds: "out of bounds (1 to 5)",
    },
    builtWith: {
      title: "Built with",
      items: [
        "Claude",
        "Rust",
        "axum",
        "kube-rs",
        "Chaos Mesh",
        "Prometheus",
        "Argo CD",
        "GitHub Actions",
        "k3d",
        "k6",
      ],
    },
    cta: {
      title: "Does your agent hold up against chaos?",
      text: "Pick the Claude models and the rules, and let the arena decide.",
      setUpMatch: "Start a match",
    },
    footer: {
      about: "Chaos Arena · a DevOps and AI learning project",
      version: "v1",
    },
  },

  // --- New match (src/screens/new-match) ---
  newMatch: {
    title: "New match",
    heading: "Set up the matchup",
    intro: "Pick the brain of each side, the Claude connection and the rules.",
    // While the model catalogue (GET /api/models) loads.
    loading: "Loading the models and connections…",

    // The two side cards.
    sides: {
      red: {
        title: "Red · attack",
        // Accessible name of the AI / Baseline control.
        kindLabel: "Red player",
        ai: "An AI picks the fault that will hurt the most and justifies its choice.",
        baseline: "Baseline opponent to measure the value of Red AI.",
      },
      blue: {
        title: "Blue · defence",
        kindLabel: "Blue player",
        ai: "The on-call agent under evaluation: it investigates through tool calls and files a diagnosis.",
        baseline: "Baseline opponent to measure the value of Blue AI.",
      },
    },
    kinds: {
      ai: "AI",
      baseline: "Baseline",
    },
    // Title above the list of a side, for each kind of player.
    listTitles: {
      ai: "Model",
      baseline: "Baseline opponent",
    },
    // Badge and description of a model row, keyed by the model id of the
    // catalogue (GET /api/models), which gives the name. A model without an
    // entry here is listed with its name only.
    models: {
      "claude-opus-5-5": {
        badge: "Recommended for Blue",
        description: "The most reliable for multi-step investigations",
      },
      "claude-sonnet-5-5": {
        badge: "Balanced",
        description: "Fast and solid, ideal for Red",
      },
      "claude-haiku-5-5": {
        badge: "Fastest",
        description: "Answers in a few seconds, shorter reasoning",
      },
      "claude-fable-5-2": {
        badge: "Max · Ultra",
        description: "The most powerful, for the trickiest faults",
      },
      "llama3.3": {
        badge: "Offline",
        description: "Free, but less reliable tool calls",
      },
    },
    // Under a model row the selected connection does not offer.
    notOffered: (connection: string) => `Not offered on ${connection}`,
    // Accessible text of the 3-bar speed indicator of a model.
    speed: {
      1: "Speed 1 of 3",
      2: "Speed 2 of 3",
      3: "Speed 3 of 3",
    },
    // Keyed by baseline id.
    baselines: {
      random: {
        name: "Random Red",
        description: "Draws a fault at random",
      },
      runbook: {
        name: "Blue runbook",
        description: "Fixed-rule script, no AI",
      },
    },
    baselineBadge: "Baseline",

    // The connection card. Modes are keyed by connection (Connection in
    // src/types); `note` is the explanation shown under the options while
    // the mode is selected.
    connection: {
      title: "Claude connection",
      // Whether the referee can use the selected connection now.
      status: {
        connected: "Account connected",
        notConnected: "Not connected",
      },
      // Under a connection the referee cannot use now.
      unavailable: "Not available on the referee",
      modes: {
        api_credits: {
          name: "Plan API credits",
          description:
            "Max and Ultra include monthly API credits ($100 on Max). Console API key linked to the plan.",
          note: "Recommended for the arena: the agents run with an API key, without eating into your Claude and Claude Code usage limits. Credits do not roll over from one month to the next.",
        },
        claude_code_session: {
          name: "Claude Code session (claude -p)",
          description:
            "Signed in with your account: every call counts against the plan limits (5-hour session and weekly).",
          note: "Easy to set up, but a 20-round tournament can exhaust a 5-hour session: keep it for short tests.",
        },
        local_ollama: {
          name: "Local Ollama",
          description:
            "No account needed. Handy for developing without spending anything.",
          note: "Useful in development. The tournament results will not be comparable to those obtained with Claude.",
        },
      },
    },

    // The rules card.
    rules: {
      title: "Rules",
      rounds: "Rounds",
      maxRoundDuration: "Max round duration",
      blueBudget: "Blue budget",
      // What Blue may spend in one round.
      budget: (toolCalls: number, actions: number) =>
        `${toolCalls} ${toolCalls === 1 ? "call" : "calls"} · ${actions} ${actions === 1 ? "action" : "actions"}`,
      faults: "Faults allowed for Red",
      faultCount: (allowed: number, total: number) => `${allowed} / ${total}`,
      // Under the toggles while one fault only is allowed: why it cannot be
      // turned off.
      lastFault: "At least one fault stays allowed.",
      allFaults: "Select all",
      mode: "Game mode",
      presets: {
        max: {
          label: "Max",
          description:
            "Both sides at full strength: Red may launch 2 faults at once, at full power, without the balance rules. The referee no longer repairs: Blue has to repair before time runs out, or Red wins. Blue gets 50 calls and 8 actions.",
        },
        standard: {
          label: "Standard",
          description:
            "The usual rules: up to 2 faults at once, and a fault Blue names correctly is removed by the referee.",
        },
        restricted: {
          label: "Restricted",
          description:
            "One gentle fault per round, removed by the referee as soon as Blue names it. To discover the game.",
        },
        custom: {
          label: "Custom",
          description: "Set each rule one by one below.",
        },
      },
      maxFaults: "Faults at once",
      intensity: "Fault strength",
      intensities: { gentle: "Gentle", full: "Full" },
      blueCalls: "Blue calls",
      blueActions: "Blue actions",
      refereeRepairs: {
        label: "The referee removes a fault when Blue names it",
        description:
          "Off: the fault stays and Blue has to repair it; the referee only cleans up at the end of the round.",
      },
      relaxedPairs: {
        label: "Lift the balance rules",
        description:
          "Allows 2 faults that change a deployment (on 2 services) and the same fault two rounds in a row. The rules that keep a fault from hiding another stay.",
      },
      safety:
        "Always on, whatever the mode: faults only touch the demo application (namespace arena), never the referee, the agents, the database or the server; every round has a time limit and every fault is removed at its end.",
      // The switch that has the two models swap sides every round
      // (alternate_roles), to compare them head to head.
      alternateRoles: {
        label: "Swap roles every round",
        description:
          "Red's model attacks in odd rounds and Blue's in even rounds. Each pair of rounds uses the same fault, so the two models are compared on equal terms.",
      },
      // Keyed by fault kind (FaultKind in src/types): the name of the fault
      // and how the referee injects it (crates/common/src/fault.rs).
      kinds: {
        pod_kill: { label: "Pod killed", technique: "PodChaos" },
        network_latency: {
          label: "Network latency",
          technique: "NetworkChaos delay",
        },
        packet_loss: { label: "Packet loss", technique: "NetworkChaos loss" },
        http_error: { label: "Error responses", technique: "HTTPChaos abort" },
        cpu_stress: { label: "CPU saturated", technique: "StressChaos CPU" },
        memory_stress: {
          label: "Memory saturated",
          technique: "StressChaos memory",
        },
        bad_config: { label: "Bad configuration", technique: "wrong variable" },
        scale_to_zero: { label: "Service stopped", technique: "replicas = 0" },
      },
    },

    // Units of the durations of the screen.
    units: {
      hours: (hours: string) => `${hours} h`,
      minutes: (minutes: string) => `${minutes} min`,
      seconds: (seconds: string) => `${seconds} s`,
    },

    // The summary bar and the launch button.
    summary: {
      label: "Match summary",
      // Before each name of the matchup, for screen readers: the side chips
      // show it.
      sides: { red: "Red:", blue: "Blue:" },
      versus: "vs",
      rounds: (rounds: number) =>
        `${rounds} ${rounds === 1 ? "round" : "rounds"}`,
      duration: (duration: string) => `about ${duration}`,
      noDuration: "duration not estimated",
      credits: (amount: string) => `about ${amount} in credits`,
      noCredits: "no credits consumed",
      creditsUnknown: "credits not estimated",
      // Amber badge next to the line while it shows an estimate.
      estimate: "Estimate",
      launch: "Start the match",
      launching: "Starting the match…",
    },

    // Why the match cannot start yet: a rule of the referee that the
    // configuration breaks (docs/read-api.md, POST /api/tournaments). Shown
    // under the summary; the launch button waits until there is none.
    problems: {
      sides: { red: "Red", blue: "Blue" },
      label: {
        name: (max: number) =>
          `The name of the match must not be blank and must hold at most ${max} characters.`,
        series: (max: number) =>
          `The series of the match must not be blank and must hold at most ${max} characters.`,
      },
      blankModel: (side: string) => `Pick a model for ${side}.`,
      rounds: (rounds: number, min: number, max: number) =>
        `A match has ${min} to ${max} rounds, not ${rounds}.`,
      roundDuration: "The max round duration must be longer than zero.",
      toolCalls: "Blue budget must allow at least one call.",
      noFault: "Allow at least one fault.",
      alternateRolesNeedModels: "Swapping roles needs an AI on both sides.",
      alternateRolesOddRounds: (rounds: number) =>
        `Swapping roles needs an even number of rounds, not ${rounds}.`,
      unknownModel: (side: string, model: string) =>
        `${side} plays ${model}, a model the referee does not offer.`,
      noModel: (connection: string) =>
        `${connection} offers no model: pick another connection.`,
      unavailable: (connection: string) =>
        `${connection} is not available on the referee: pick another connection.`,
    },

    // The referee plays one match at a time (409 tournament_running).
    running: {
      title: "A match is already running",
      text: "The referee plays one match at a time. Follow the current one on the Live screen, or start this one once it is over.",
      live: "Go to the Live screen",
    },
    // Next to a launch that got no usable answer: it may have started.
    checkLive: "Check the Live screen",
  },

  // --- Live (src/screens/live) ---
  live: {
    story: {
      title: "What is happening",
      replayTitle: "The round in plain words",
      hint: "The round in plain words. « Details » opens the technical view on that moment.",
      empty: "Nothing yet: the round has not started.",
      attack: "Red launches its attack (it stays secret until the end).",
      details: "Details",
      diagnosis: {
        correct: "Blue names the right fault ✓",
        partial: "Blue names a half-right fault",
        wrong: "Blue names the wrong fault ✗",
      },
    },
    view: {
      label: "View",
      simple: "Simple",
      technical: "Technical",
      hint: "Simple: the essentials in everyday words. Technical: the commands, the measures and the costs.",
    },
    title: "Live",

    // Header: the status badge and the sentence next to it, keyed by status
    // (src/screens/live/header/liveStatus.ts).
    status: {
      connecting: {
        badge: "Connecting…",
        hint: "Opening the stream of the referee.",
      },
      reconnecting: {
        badge: "Reconnecting…",
        hint: "No connection to the referee. Retrying.",
        // With a round on screen.
        stale:
          "No connection to the referee. Retrying; what you see is the last state received.",
      },
      waiting: {
        badge: "Waiting",
        hint: "Connected. No round has been opened yet.",
      },
      live: {
        badge: "Live",
        hint: "",
      },
      finished: {
        badge: "Round over",
        hint: "Waiting for the next round.",
      },
      // The latest tournament was stopped, by the operator or the referee.
      stopped: {
        badge: "Stopped",
        hint: "The tournament was stopped: no other round will start.",
        because: (reason: string) =>
          `The tournament was stopped: ${reason}. No other round will start.`,
      },
    },
    // Header: stopping the running tournament
    // (src/screens/live/header/StopTournament.tsx).
    stop: {
      button: "Stop the tournament",
      confirm: {
        title: "Stop the tournament?",
        text: "The round being played ends now as stopped and its fault is removed from the cluster. No other round starts, and a stopped tournament cannot be resumed.",
        cancel: "Keep playing",
        confirm: "Stop now",
        busy: "Stopping…",
      },
      done: "The tournament is stopped.",
    },
    // Shown with ?demo=1, when the screen plays its sample round.
    sample: {
      badge: "Sample data",
      hint: "A sample round played in this browser, not by the referee.",
    },
    round: (number: string) => `Round ${number}`,
    noRound: "No round yet",

    // Header: the phase timeline. Segments and states are keyed as in
    // src/screens/live/header/phaseTimeline.ts.
    timeline: {
      label: "Round phases",
      segments: {
        calm: "Calm",
        attack: "Attack",
        detection: "Detection",
        repair: "Repair",
        recovery: "Back to green",
        reveal: "Reveal",
      },
      states: {
        done: "done",
        current: "current phase",
        upcoming: "not reached yet",
        skipped: "skipped",
        unknown: "not received",
      },
      current: (name: string, position: number, count: number) =>
        `Current phase: ${name}, ${position} of ${count}.`,
      none: "No round in progress.",
    },

    // Header: the round clock.
    clock: {
      label: "Round clock",
      empty: "--:--",
      notStarted: "not started",
      elapsed: "elapsed",
      limit: (limit: string) => `of ${limit}`,
    },

    // The big score of a side (src/screens/live/scoreboard).
    score: {
      label: {
        red: "Red, tournament score",
        blue: "Blue, tournament score",
      },
      empty: "–",
      none: "no score yet",
    },

    // The rounds strip. Cell states are keyed as in
    // src/screens/live/rounds/roundsStrip.ts.
    rounds: {
      title: "Rounds",
      tally: (blue: number, red: number) => `Blue ${blue}, Red ${red}`,
      empty: "No round played yet.",
      cell: (number: number, state: string) => `Round ${number}: ${state}`,
      states: {
        red: "won by Red",
        blue: "won by Blue",
        playing: "in progress",
        no_winner: "no winner",
        unknown: "result not loaded",
        upcoming: "not played yet",
      },
    },
    answerSheet: {
      label: "Red's answer sheet",
      hidden: "hidden",
      reveal: "Reveal",
      revealHint: "Revealed when the round is over.",
      none: "no attack recorded",
      attack: (fault: string, target: string) => `${fault} · ${target}`,
      // The two faults of a combined attack, each written with `attack`.
      combined: (first: string, second: string) => `${first} + ${second}`,
      combinedLabel: "Combined attack: two faults at once",
    },
    // Keyed by fault kind (FaultKind in src/types).
    faults: {
      pod_kill: "Pod killed",
      network_latency: "Network latency",
      packet_loss: "Packet loss",
      http_error: "Error responses",
      cpu_stress: "CPU saturated",
      memory_stress: "Memory saturated",
      bad_config: "Bad configuration",
      scale_to_zero: "Service stopped",
    },

    // Body of a block that is not built yet. Goes away with the last one.
    placeholder: "Not built yet.",

    // One sub-section per block still to build, named after its folder in
    // src/screens/live/. Add the strings of a block inside its own
    // sub-section only.

    // Agent cards (src/screens/live/agents).
    agents: {
      // Title of a card: the name of the side and, muted, its role.
      name: {
        red: "Red",
        blue: "Blue",
      },
      role: {
        red: "attack",
        blue: "defence",
      },
      // Shown, muted, for a value the stream has not given yet.
      empty: "–",
      // The model of the side, under its score.
      model: {
        label: "Model",
        unknown: "not known yet",
        // After the model, in the even rounds of a match that swaps roles:
        // the two models play the other way round.
        swapped: "roles swapped",
        slot: (slot: string) => `Player ${slot}`,
      },

      // The state line, keyed by state (src/screens/live/agents/agentState.ts).
      state: {
        connecting: "Connecting…",
        disconnected: "Disconnected",
        no_round: "Waiting for a round",
        waiting: "Waiting",
        not_started: "Not started yet",
        waiting_turn: "Waiting for its turn",
        thinking: "Thinking…",
        watching_impact: "Watching the impact",
        waiting_result: "Waiting for the result",
        watching: "Watching",
        investigating: (searches: number) =>
          `Investigating · ${searches} ${searches === 1 ? "search" : "searches"}`,
        repairing: "Repairing",
        waiting_green: "Waiting for green",
        won: "Round won",
        lost: "Round lost",
        no_winner: "Round over · no winner",
      },

      // The reasoning terminal.
      terminal: {
        label: {
          red: "Red's reasoning",
          blue: "Blue's reasoning",
        },
        // Nothing was written, in each situation.
        noRound: "No round in progress.",
        empty: "Nothing written yet.",
        none: "No reasoning was received.",
        dropped: "Earlier lines are no longer shown.",
        // What a screen reader hears when a line is complete.
        announce: (name: string, line: string) => `${name}: ${line}`,
        // Red's reasoning while its round is played. Fixed blocks: the same
        // whatever Red wrote, they say nothing of it, not even its length.
        masked: "████████ ██████ ███ ███████",
        maskedLabel: "Hidden until the round is over.",
      },

      // Red's attack, at the top of its terminal: a key and its value.
      attack: {
        key: "attack",
        pending: "not sent yet",
        // Fixed blocks: the same for every attack, they say nothing about it.
        masked: "type=███████ target=██████",
        maskedLabel: "hidden until the round is over",
        none: "none recorded",
        // The intensity has no unit: the stream does not say which one.
        revealed: (kind: string, target: string, intensity: number | null) =>
          intensity === null
            ? `type=${kind} target=${target}`
            : `type=${kind} target=${target} intensity=${intensity}`,
        refereeKey: "referee",
        accepted: "accepted · within bounds",
        whyKey: "why",
      },

      // The numbers under the terminal.
      stats: {
        input: "Input tokens",
        // Tooltip of the input tokens: the three counts they add up.
        inputDetail: (fresh: string, written: string, read: string) =>
          `${fresh} new, ${written} written to the prompt cache, ${read} read from it`,
        output: "Output tokens",
        toolCalls: "Tool calls",
        refused: (count: number) => `${count} refused`,
        actions: "Actions",
        attacks: "Attacks",
        thinking: "Thinking",
        // "12 / 30", once the limit is known.
        quota: (used: string, limit: string) => `${used} / ${limit}`,
        seconds: (seconds: string) => `${seconds} s`,
        minutes: (minutes: number, seconds: string) =>
          `${minutes} min ${seconds} s`,
        none: "nothing yet",
      },

      // Under the numbers: what the side's model calls of the round cost,
      // as the agents estimate it. No secret, Red's included.
      cost: {
        label: "Cost this round",
        // Amber badge next to the label.
        estimate: "Estimate",
        // What a screen reader hears in place of the label and its badge,
        // before the amount.
        spoken: (side: string) => `${side}, estimated cost this round`,
      },
    },

    // The activity timeline of an agent card (src/screens/live/activity):
    // each step with its command, why the agent made it, the referee's
    // verdict, what came back, the points it moved and what it cost.
    activity: {
      title: "Activity",
      // Accessible name of the timeline.
      log: {
        red: "Red's steps, newest at the bottom",
        blue: "Blue's steps, newest at the bottom",
      },
      steps: (count: number) => (count === 1 ? "1 step" : `${count} steps`),
      // Keyed by Verdict (src/screens/live/activity/steps.ts).
      verdicts: {
        running: "running",
        allowed: "allowed",
        refused: "refused",
        failed: "failed",
        missing: "no result",
      },
      // Read before the parts of a step that have no visible label.
      reasonLabel: "Why",
      commandLabel: "Command",
      resultLabel: "Result",
      // The points of the round a step moved, per side.
      points: (side: string, points: string) => `${side} ${points}`,
      pointsLabel: "Points",
      // What the thinking behind a step cost, as estimated.
      costLabel: "Model cost since the previous step, estimated",
      // A declaration: what Blue declared, on what, and its grade.
      declaration: {
        title: "Diagnosis declared",
        claim: (fault: string, service: string) => `${fault} on ${service}`,
        evidence: "Evidence",
        noReason: "No reason written before the declaration.",
        basedOn: "Based on",
        noObservation: "No observation since the previous declaration.",
        more: (count: number) =>
          count === 1
            ? "and 1 earlier observation"
            : `and ${count} earlier observations`,
        grade: "Grade",
        awaiting: "awaiting the referee",
      },
      // The latest thing the side wrote, after its last step.
      thought: {
        label: "Thinking",
        latest: "Latest words",
      },
      // Red while its round is played: what it does, never what or why.
      sealed: {
        observe: "Observing the cluster",
        act: "Acting on the cluster",
        status: {
          running: "running",
          done: "done",
          refused: "refused",
        },
        thinking: "Thinking",
        hidden:
          "Commands, reasons and results are revealed when the round is over.",
        masked: "████████ ██████ ███ ███████",
        maskedLabel: "hidden until the round is over",
      },
      // Red's attack, where it happened in the timeline.
      attack: {
        title: "Attack launched",
        pending: "Choosing its attack",
        masked: "type=███████ target=██████",
        maskedLabel: "fault and target hidden until the round is over",
        why: "Why",
      },
      // Notes and the end of the timeline.
      empty: {
        noRound: "Waiting for a round.",
        notYet: (side: string) => `${side} has not acted yet.`,
        none: (side: string) => `${side} took no step in this round.`,
      },
      trimmed: (count: number) =>
        count === 1
          ? "1 earlier step is not shown."
          : `${count.toLocaleString("en-US")} earlier steps are not shown.`,
      incomplete:
        "Part of this round was not received: steps may be missing here.",
      disconnected:
        "Stream disconnected: nothing new is shown until it is back.",
      roundOver: "Round over.",
      jump: "Jump to latest",
      jumpWithNew: (count: number) => `Jump to latest · ${count} new`,
      // Said by a screen reader: once per change, briefly.
      announce: {
        redObserves: "Red is observing the cluster.",
        redAttacked: "Red launched its attack.",
      },
    },

    // Words shared with the activity timeline: tags, refusal reasons,
    // grades and the result lines (src/screens/live/searches).
    searches: {
      title: "Blue's searches, live",
      source: "via the referee",
      // Accessible name of the terminal.
      log: "Blue's tool calls, newest at the bottom",

      // Kind tags, keyed by ToolTag (src/screens/live/searches/command.ts).
      tags: {
        promql: "promql",
        k8s: "k8s",
        logs: "logs",
        action: "action",
        declare: "declare",
        unknown: "unknown",
      },
      // Time of a call when the start of the round was not received.
      noClock: "--:--",
      noClockLabel: "time not known",

      // Result lines.
      running: "running…",
      noResult: "no result received",
      noOutput: "(no output)",
      error: "error:",
      refused: "refused",
      refusal: (reason: string, message: string) =>
        message === "" ? reason : `${reason}: ${message}`,
      // Keyed by refusal reason (RefusalReason in src/types).
      reasons: {
        tool_not_allowed: "tool not allowed",
        invalid_arguments: "invalid arguments",
        out_of_bounds: "out of bounds",
        call_budget_exhausted: "call budget exhausted",
        action_limit_reached: "action limit reached",
        attempts_exhausted: "no diagnosis attempt left",
      },
      // Keyed by grade (DiagnosisOutcome in src/types).
      grades: {
        correct: "correct",
        partial: "partial",
        wrong: "wrong",
      },
      diagnosis: (fault: string, service: string) => `${fault} on ${service}`,
      attempt: (number: string) => `attempt ${number}`,
      attemptsLeft: (left: number) => {
        if (left === 0) {
          return "no attempt left";
        }
        return left === 1 ? "1 attempt left" : `${left} attempts left`;
      },
      showAll: (hidden: number) =>
        `Show all (${hidden.toLocaleString("en-US")} more characters)`,
      showLess: "Show less",

      // Notes and last line of the terminal.
      empty: {
        noRound: "Waiting for a round. Blue's tool calls will be listed here.",
        notYet: "Blue has not called a tool yet.",
        none: "Blue called no tool in this round.",
      },
      trimmed: (count: number) =>
        count === 1
          ? "1 earlier call is not shown."
          : `${count.toLocaleString("en-US")} earlier calls are not shown.`,
      incomplete:
        "Part of this round was not received: calls may be missing here.",
      disconnected:
        "Stream disconnected: nothing new is shown until it is back.",
      roundOver: "Round over.",
      jump: "Jump to latest",
      jumpWithNew: (count: number) => `Jump to latest · ${count} new`,

      // Said by a screen reader when the terminal changes
      // (src/screens/live/searches/announce.ts).
      announce: {
        called: (tool: string) => `Blue called ${tool}.`,
        calledMany: (count: number, tool: string) =>
          `${count} new calls by Blue, the latest to ${tool}.`,
        refused: (tool: string, reason: string) =>
          `Blue's call to ${tool} was refused: ${reason}.`,
        failed: (tool: string) => `${tool} failed.`,
        failedMany: (count: number) => `${count} calls failed.`,
        graded: (grade: string, attemptsLeft: string) =>
          `Diagnosis graded ${grade}, ${attemptsLeft}.`,
      },
    },

    // Service traffic map (src/screens/live/traffic).
    traffic: {
      title: "Service traffic map",
      ms: (value: string) => `${value} ms`,
      noValue: "–",
      noValueSpoken: "no value",
      // State of a service, from its own p95. Keyed as ServiceStatus in
      // src/screens/live/traffic/trafficState.ts.
      status: {
        unknown: "no reading",
        silent: "silent",
        unrated: "not rated",
        ok: "normal",
        slow: "slow",
      },
      // Third line of a service card, when it says more than the status.
      slowBy: (delta: string) => `slow ${delta}`,
      slowBySpoken: "above its calm median",
      p95: "p95",
      // The error rate of the gateway, at the right of the title.
      errors: {
        readout: (percent: string) => `errors ${percent}`,
        high: (percent: string) => `errors ${percent} · high`,
        // Keyed as ErrorStatus in trafficState.ts.
        status: {
          unknown: "no reading",
          silent: "no value",
          unrated: "not rated",
          ok: "normal",
          high: "high",
        },
      },
      // Label of a call whose service reports nothing.
      edgeSilent: "no data",
      // Mark on the service Red attacked, once the round is over.
      attacked: "attacked",
      estimate: "Estimate",
      // The line under the map. Keyed as TrafficNote in trafficText.ts.
      note: {
        noRound: "No round in progress.",
        noSample: "Waiting for the first reading of the round.",
        stale: (seconds: number) =>
          `No new reading for ${seconds} s. This is the last one.`,
        noBaseline: "No calm baseline yet: values are shown, not rated.",
        legend: "Slow, in red: a p95 well above its median of the calm phase.",
      },
      // Text alternative of the diagram.
      summary: {
        topology: "gateway calls tasks; tasks calls notifier and PostgreSQL.",
        noRound: "No round in progress.",
        noSample: "No reading yet.",
        stale: (seconds: number) =>
          `No new reading for ${seconds} seconds; this is the last one.`,
        service: {
          silent: (name: string) => `${name}: silent, it reports no latency.`,
          unrated: (name: string, p95: string) =>
            `${name}: p95 ${p95}, not rated.`,
          ok: (name: string, p95: string) => `${name}: p95 ${p95}, normal.`,
          slow: (name: string, p95: string, delta: string) =>
            `${name}: p95 ${p95}, slow, ${delta} above its calm median.`,
        },
        errors: {
          silent: "Gateway error rate: no value.",
          unrated: (rate: string) => `Gateway error rate: ${rate}, not rated.`,
          ok: (rate: string) => `Gateway error rate: ${rate}, normal.`,
          high: (rate: string, baseline: string) =>
            `Gateway error rate: ${rate}, high, its calm median was ${baseline}.`,
        },
        postgres: "PostgreSQL has no metrics in this stream.",
        attacked: (target: string, fault: string) =>
          `Red attacked ${target}: ${fault}.`,
      },
      // Announced when a state changes.
      announce: {
        service: (name: string, status: string) => `${name}: ${status}.`,
        errors: (status: string) => `Gateway errors: ${status}.`,
      },
    },

    // Latency chart (src/screens/live/latency).
    latency: {
      title: "p95 latency · gateway",

      // At the right of the title: the latest value and where it is heading.
      value: (latency: string) => `${latency} ms`,
      noValue: "no value",
      none: "–",
      trends: {
        rising: "rising",
        falling: "falling",
        steady: "steady",
      },
      threshold: (latency: string) => `threshold ${latency} ms`,
      // In front of the value while the connection to the referee is down.
      stale: "last received",

      // Accessible name of the chart; its description is `summary` below.
      chart: "p95 latency of the gateway over the round",
      axis: {
        // Grid lines, keyed by latency in milliseconds (GRID_MS in
        // src/screens/live/latency/scale.ts).
        latency: {
          10: "10 ms",
          100: "100 ms",
          1000: "1 s",
        },
        time: "round time",
        // In place of "00:00" when the start of the round was not received.
        firstSample: "first sample",
      },
      empty: {
        noRound: "No round in progress.",
        noSample: "Waiting for the first sample.",
      },
      legend: {
        label: "Markers",
        attack: "attack",
        diagnosis: (outcome: string) => `${outcome} diagnosis`,
        threshold: "SLO threshold",
      },
      // Keyed by grade (DiagnosisOutcome in src/types).
      outcomes: {
        correct: "correct",
        partial: "partial",
        wrong: "wrong",
      },

      // Text alternative of the chart: sentences put one after the other.
      summary: {
        noRound: "No round in progress.",
        noSample: "No latency sample received yet.",
        scale: "Logarithmic scale from 1 ms to 10 s.",
        latest: (value: string) => `Latest p95: ${value}.`,
        latestMoving: (
          value: string,
          trend: string,
          from: string,
          over: string,
        ) => `Latest p95: ${value}, ${trend} from ${from} ${over} earlier.`,
        latestSteady: (value: string, over: string) =>
          `Latest p95: ${value}, steady over the last ${over}.`,
        noValue: "The latest sample has no value: the gateway reported none.",
        lastValue: (value: string, time: string) =>
          `Last value: ${value} at ${time}.`,
        seconds: (count: number) => `${count} s`,
        minutes: (count: number) => `${count} min`,
        above: (threshold: string) =>
          `Above the SLO threshold of ${threshold}.`,
        within: (threshold: string) =>
          `Within the SLO threshold of ${threshold}.`,
        attack: (time: string) => `Attack applied at ${time}.`,
        noAttack: "No attack yet.",
        diagnosis: (attempt: number, time: string, outcome: string) =>
          `Diagnosis ${attempt} at ${time}: ${outcome}.`,
        noDiagnosis: "No diagnosis yet.",
        over: "The round is over.",
        stale: "No connection to the referee: this is the last state received.",
      },
    },

    // Claude usage card (src/screens/live/usage).
    usage: {
      title: "Claude usage",
      // Amber badge of the card while it shows the sample round (?demo=1).
      sample: "Sample data",
      subtitle: "Model calls of both agents, as they report them",
      sides: {
        red: "Red",
        blue: "Blue",
      },

      tokens: {
        label: "Tokens this round",
        none: "–",
        share: (side: string, percent: number) => `${side} ${percent}%`,
        noCall: (side: string) => `${side}: no model call`,
        empty: "No model call yet in this round.",
        noRound: "No round in progress.",
      },

      credits: {
        label: "API credits this month",
        of: (used: string, included: string) => `${used} / ${included}`,
        used: (used: string) => `${used} used`,
        unavailable: "not available",
        unavailableHint:
          "Monthly credits are reported by the usage API, not by the live stream.",
        noAllowance: "The monthly allowance is not known to the referee.",
      },

      // The three mini stats.
      stats: {
        round: "This round",
        tournament: "Tournament",
        // In place of "Tournament" when rounds of it are missing.
        roundsSeen: (count: number) =>
          count === 1 ? "1 round seen" : `${count} rounds seen`,
        calls: "LLM calls",
        none: "–",
      },

      // Amber badge in front of the note about costs.
      estimate: "Estimate",
      notes: {
        definitions:
          "Costs are the agents' own estimates, not an invoice. Tokens count input, output, cache writes and cache reads.",
        partialTournament: (count: number) =>
          count === 1
            ? "No tournament total here: only the round this page received is counted."
            : `No tournament total here: only the ${count} rounds this page received are counted.`,
        incompleteRound:
          "Part of this round was not received: its numbers may be short.",
        stale:
          "No connection to the referee: these are the last totals received.",
      },
    },

    // The 3D arena above the agent cards (src/screens/live/arena).
    arena: {
      title: "Arena",
      role: "the rack takes the leader's color",
      // The button that hides or shows the scene. The hidden end completes
      // what a screen reader hears: "Hide the arena".
      hide: "Hide",
      show: "Show",
      target: " the arena",
      // Under the still picture shown where 3D is not available, or failed.
      still: "Still picture: 3D is not available in this browser.",
      sides: {
        red: "Red",
        blue: "Blue",
      },
      colors: {
        red: "red",
        blue: "blue",
      },
      // Text alternative of the scene: sentences put one after the other.
      // Activity only: never what a side wrote or which fault Red chose.
      summary: {
        noRound: "No round in progress.",
        noScore: "No score yet: the rack is neutral.",
        level: (points: number) =>
          `Level at ${points} points: the rack is neutral.`,
        leads: (leader: string, ahead: number, behind: number, color: string) =>
          `${leader} leads ${ahead} to ${behind}: the rack glows ${color}.`,
        // Keyed by pose (src/screens/live/arena/pose.ts).
        poses: {
          idle: (side: string) => `${side} is resting.`,
          typing: (side: string) => `${side} is typing.`,
          cheer: (side: string) => `${side} cheers.`,
          slump: (side: string) => `${side} slumps.`,
        },
        // The beacon on the rack, keyed by health (src/screens/live/arena/view.ts).
        health: {
          none: "",
          healthy: "The service is healthy.",
          fault: "The attack has landed: a fault is active.",
          recovering: "The fault was found: the service is recovering.",
        },
      },
    },
  },

  // --- Results (src/screens/results) ---
  results: {
    title: "Results",
    loading: "Loading the results…",
    // In place of a number that does not exist: a rate without rounds, a
    // median without values (docs/read-api.md, Derived numbers). `noneSpoken`
    // is what a screen reader hears instead of the dash.
    none: "–",
    noneSpoken: "no value",
    separator: " · ",
    percent: (value: string) => `${value}%`,
    seconds: (seconds: number) => `${seconds} s`,
    minutes: (minutes: number, seconds: string) =>
      `${minutes} min ${seconds} s`,

    // `/results` without an id: the latest tournament created, as the usage
    // report names it.
    latest: {
      loading: "Looking for the latest tournament…",
      empty: "No tournament yet",
      emptyText:
        "The results of a tournament show up here as soon as it starts.",
      newMatch: "Set up a match",
    },
    empty: "These results hold no matchup",

    // The line above the title.
    overview: {
      series: (name: string) => `Series ${name}`,
      matchups: (count: number) =>
        count === 1 ? "1 matchup" : `${count} matchups`,
      rounds: (total: number) => (total === 1 ? "1 round" : `${total} rounds`),
      played: (played: number, total: number) =>
        `${played} of ${total} rounds played`,
    },
    // Badge of the header while a matchup of the series is being played.
    running: "Running",

    tabs: {
      label: "Matchups",
      // Read after the label of a matchup that is being played.
      running: ", running",
    },
    // The three matchups of the evaluation, keyed by shape
    // (src/screens/results/matchups.ts): the tab and the question it answers.
    matchups: {
      ai_vs_ai: {
        label: "Red AI vs Blue AI",
        question:
          "The main match: who gets the upper hand when both sides are AIs?",
      },
      ai_vs_runbook: {
        label: "Blue AI vs runbook",
        question: "Does the AI on defence do better than a fixed-rule script?",
      },
      random_vs_ai: {
        label: "Red AI vs random",
        question: "Does the AI on attack do more damage than chance?",
      },
      // Any other matchup: two baselines, or a shape the series holds twice.
      other: {
        question: "How did Blue hold up in this matchup?",
      },
    },
    // A matchup the series has no Red AI vs Blue AI matchup to compare with,
    // keyed by shape.
    unmatched: {
      ai_vs_runbook:
        "No Red AI vs Blue AI matchup with the same Red model in this series yet: these are the runbook's numbers alone.",
      random_vs_ai:
        "No Red AI vs Blue AI matchup with the same Blue model in this series yet: these are Blue's numbers against random Red alone.",
    },
    // The comparison of the two models of a match that swaps roles every
    // round (MatchupResults.head_to_head, src/screens/results/HeadToHead.tsx).
    headToHead: {
      title: "Head to head",
      caption:
        "The two models swapped sides every round. Each pair of rounds used the same fault. Points, wins and cost count every round a model played. The medians cover the rounds it defended.",
      // Accessible name of the column of the row labels.
      metric: "Measure",
      winner: (model: string) => `Winner: ${model}`,
      // Read after the model that won, in the header of its column.
      winnerSpoken: ", winner",
      draw: "Draw: neither model is ahead",
      rows: {
        points: "Points",
        wonAttacking: "Rounds won attacking",
        wonDefending: "Rounds won defending",
        detection: "Detection median",
        recovery: "Recovery median",
        cost: "Cost",
        combined: "Combined attacks",
      },
      count: (won: number, of: number) => `${won} / ${of}`,
      countSpoken: (won: number, of: number) => `${won} of ${of}`,
    },
    // The label of a matchup outside the three, when its tournament has no
    // name.
    players: {
      red: { ai: "Red AI", random: "Random Red" },
      blue: { ai: "Blue AI", runbook: "Blue runbook" },
      versus: (red: string, blue: string) => `${red} vs ${blue}`,
      // Tabs that would read the same: the second one and the next are
      // numbered in the order of the series.
      numbered: (label: string, position: number) => `${label} (${position})`,
    },
    // Where a matchup of the tab stands, when it is not finished.
    status: {
      running: (label: string, finished: number, total: number) =>
        `${label} is still being played: ${finished} of ${total} rounds finished. Its numbers count finished rounds only and refresh by themselves.`,
      stopped: (label: string, finished: number, total: number) =>
        `${label} was stopped after ${finished} of ${total} rounds.`,
      stoppedBecause: (
        label: string,
        finished: number,
        total: number,
        reason: string,
      ) =>
        `${label} was stopped after ${finished} of ${total} rounds: ${reason}`,
      watchLive: "Watch it live",
    },
    // The two series a tab compares: the bars, the table, the takeaways.
    series: {
      blueAi: "Blue AI",
      runbook: "Blue runbook",
      againstRandom: "Against random Red",
      againstRedAi: "Against Red AI",
    },

    // The four KPI cards (src/screens/results/kpis.ts).
    kpis: {
      label: "Key numbers",
      // One side of a value that compares two: "AI 82%".
      part: (side: string, value: string) => `${side} ${value}`,
      blue: "Blue",
      red: "Red",
      ai: "AI",
      script: "script",
      random: "random",
      nothingYet: "no finished round to measure yet",

      finalScore: "Final score",
      scoreSoFar: "Score so far",
      roundsForBlue: (won: number, finished: number) =>
        `${won} of ${finished} ${finished === 1 ? "round" : "rounds"} for Blue`,
      noRoundFinished: "no round finished yet",
      medianDetection: "Median detection",
      afterAttack: "after the attack started",
      noDetection: "no fault detected",
      medianMttr: "Median MTTR",
      untilGreen: "until back to green",
      noResolved: "no round resolved",
      correctDiagnoses: "Correct diagnoses",
      diagnosedOf: (diagnosed: number, rounds: number) =>
        `${diagnosed} of ${rounds} ${rounds === 1 ? "round" : "rounds"} · 3 attempts maximum`,

      resolvedRounds: "Resolved rounds",
      outOfEach: (rounds: number) =>
        `out of ${rounds} ${rounds === 1 ? "round" : "rounds"} each`,
      outOfBoth: (ai: number, script: number) =>
        `out of ${ai} and ${script} rounds`,
      aiFaster: "the AI detects faster",
      scriptFaster: "the script detects faster",
      sameMedian: "the same median for both",
      networkResolved: "Network faults resolved",
      networkKinds: "latency, packet loss, error responses",
      uselessActions: "Useless actions",
      overFinished: "over the finished rounds",

      pointsTaken: "Points taken by Red",
      noRoundPlayed: "no round played yet",
      overEach: (rounds: number) =>
        `over ${rounds} ${rounds === 1 ? "round" : "rounds"} each`,
      overBoth: (ai: number, random: number) =>
        `over ${ai} and ${random} rounds`,
      undetected: "Undetected faults",
      undetectedHint: "not detected before the round ended",
      favouriteTarget: "Red AI's favourite target",
      attacksOf: (attacks: number, rounds: number) =>
        `${attacks} ${attacks === 1 ? "attack" : "attacks"} of ${rounds}`,
      noAttack: "no attack counted yet",
      ineffective: "Attacks without effect",
      ineffectiveHint: "the fault did not degrade the target",
    },

    // The paired bars (src/screens/results/FaultBars.tsx).
    bars: {
      title: "Resolved rounds by fault type",
      legend: "Series",
      // What a screen reader hears for one fault type: "Pod killed: Blue AI,
      // 95% resolved, 19 of 20; Blue runbook, no round counted."
      summary: (fault: string, series: string) => `${fault}: ${series}.`,
      series: (label: string, value: string) => `${label}, ${value}`,
      resolved: (percent: string, resolved: number, rounds: number) =>
        `${percent} resolved, ${resolved} of ${rounds}`,
      noRound: "no round counted",
      seriesSeparator: "; ",
    },

    // Key takeaways (src/screens/results/takeaways.ts): facts read from the
    // numbers of the tab by a fixed rule, not analysis.
    // The rounds table (src/screens/results/RoundsTable.tsx): one line per
    // round of the matchup on screen, linking to its replay.
    rounds: {
      title: "Rounds",
      caption:
        "Every round of this matchup. Open one to replay it step by step, with its timeline.",
      columns: {
        round: "Round",
        fault: "Fault",
        red: "Red",
        blue: "Blue",
        winner: "Winner",
        detection: "Detection",
        recovery: "Back to green",
        attempts: "Diagnoses",
        useless: "Useless actions",
        cost: "Cost",
      },
      number: (round: number) => `Round ${round}`,
      replay: (round: number) => `Replay round ${round}`,
      fault: (fault: string, target: string) => `${fault} · ${target}`,
      winners: { red: "Red", blue: "Blue" },
      noWinner: "No winner",
      running: "Playing",
      baselines: {
        random: "random",
        runbook: "runbook",
        other: "baseline",
      },
    },

    // The standings of the series (src/screens/results/Standings.tsx): the
    // duels between two models, and the best attacker and defender.
    standings: {
      podium: {
        title: "The podium",
        caption:
          "Three podiums: the champion of the whole series, the best attacker (Red), and the best defender (Blue). Each podium has its own 1st.",
        overall: "Champion (attack + defence)",
        attack: "Best attacker (Red)",
        defence: "Best defender (Blue)",
        empty: "nobody",
        places: ["1st", "2nd", "3rd"],
        won: (won: number, played: number) =>
          `${won} round${won === 1 ? "" : "s"} won out of ${played}`,
        winner: "Winner",
        table: "Ranking of every AI",
        columns: {
          rank: "Place",
          model: "AI",
          won: "Rounds won",
          attacking: "attacking",
          defending: "defending",
          rate: "Rate",
        },
      },
      title: "Standings",
      intro:
        "Every tournament of the series together: who beat whom one on one, and who attacks and defends best.",
      duels: {
        roundShort: (n: number) => `Round ${n} :`,
        title: "Duels",
        caption:
          "Two models that played each other, swapping sides: one point per round won, attacking or defending.",
        score: (a: number, b: number) => `${a} – ${b}`,
        scoreSpoken: (a: number, b: number) => `${a} rounds to ${b}`,
        won: "Winner",
        draw: "Draw",
        champion: "Champion",
        noChampion: "No champion: the duels are even",
        strip: "Round by round",
        // A cell of the strip: round n, who attacked, who won.
        round: (n: number, attacker: string, winner: string) =>
          `Round ${n}: ${attacker} attacked, ${winner} won`,
        legend: {
          first: "the duel's winner won the round",
          second: "the other won it",
          attack: "red frame: the attacker won",
        },
        attacked: "attacked",
      },
      attack: {
        title: "Best attacker",
        caption:
          "As Red. Ranked by the share of rounds won, then by the mistakes caused to Blue.",
      },
      defence: {
        title: "Best defender",
        caption:
          "As Blue. Ranked by the share of rounds won, then by the fewest wrong declarations, then by the fastest detection.",
      },
      specialities: {
        title: "Best by technology",
        caption:
          "Who defends and attacks best on each kind of fault and on each service. A specialist is best here without being first overall.",
        byFault: "By kind of fault",
        byService: "By service attacked",
        columns: {
          what: "Technology",
          defence: "Best defender",
          attack: "Best attacker",
        },
        services: {
          gateway: "gateway · entry proxy",
          tasks: "tasks · API and PostgreSQL",
          notifier: "notifier · notifications",
        },
        rounds: (n: number) => (n === 1 ? "1 round" : `${n} rounds`),
        defence: (won: number, played: number, detection: string | null) =>
          `${won}/${played} won` +
          (detection === null ? "" : `, detection ${detection}`),
        attack: (won: number, played: number) =>
          `${won}/${played} won with its own attack`,
        tied: "tied",
        specialist: "Specialist",
        nobody: "No model won here",
      },
      columns: {
        rank: "Rank",
        who: "Model",
        won: "Rounds won",
        chosen: "Own attacks",
        mistakesCaused: "Blue's mistakes per round",
        detection: "Detection",
        recovery: "Back to green",
        mistakes: "Wrong declarations",
        useless: "Useless actions",
        costPerRound: "Cost per round",
        costPerWin: "Cost per incident fixed",
      },
      won: (won: number, played: number, percent: string) =>
        `${won} / ${played} (${percent})`,
      chosen: (chosen: number, played: number) => `${chosen} / ${played}`,
      baselines: { random: "Random Red", runbook: "Runbook" },
      baseline: "baseline",
      best: "Best",
    },

    takeaways: {
      title: "Key takeaways",
      gaps: "Where the two resolution rates differ most, fault by fault.",
      extremes: "The highest and the lowest resolution rates, fault by fault.",
      nothingYet: "No finished round to read yet.",
      nothingCompared: "No fault type was played in both matchups yet.",
      best: (fault: string, resolved: number, rounds: number) =>
        `Blue's best result: ${fault}, ${resolved} of ${rounds} resolved.`,
      weakest: (fault: string, resolved: number, rounds: number) =>
        `Blue's weakest result: ${fault}, ${resolved} of ${rounds} resolved.`,
      notPlayed: (count: number) =>
        count === 1
          ? "1 fault type was not played."
          : `${count} fault types were not played.`,
      // "Blue AI" (a) against the runbook (b).
      defence: {
        aLead: (fault: string, a: string, b: string) =>
          `Blue AI's largest lead: ${fault}, ${a} resolved against ${b} for the runbook.`,
        bLead: (fault: string, a: string, b: string) =>
          `The runbook's largest lead: ${fault}, ${b} resolved against ${a} for Blue AI.`,
        aNone: "Blue AI is ahead of the runbook on no fault type.",
        bNone: "The runbook is ahead of Blue AI on no fault type.",
      },
      // Blue against random Red (a) and against Red AI (b).
      attack: {
        aLead: (fault: string, a: string, b: string) =>
          `Red AI's largest lead: ${fault}, Blue resolved ${b} against it and ${a} against random Red.`,
        bLead: (fault: string, a: string, b: string) =>
          `Random Red's largest lead: ${fault}, Blue resolved ${a} against it and ${b} against Red AI.`,
        aNone: "Red AI does more damage than random Red on no fault type.",
        bNone: "Random Red does more damage than Red AI on no fault type.",
      },
      ofRounds: (resolved: number, rounds: number) =>
        `${resolved} of ${rounds}`,
      tied: (count: number) =>
        count === 1
          ? "1 fault type is tied."
          : `${count} fault types are tied.`,
      notCompared: (count: number) =>
        count === 1
          ? "1 fault type was not played in both matchups."
          : `${count} fault types were not played in both matchups.`,
      replay: (round: number) => `Replay round ${round}, lost by Blue`,
    },

    // The table of a tab (src/screens/results/FaultTable.tsx).
    table: {
      title: (label: string) => `${label}, fault by fault`,
      fault: "Fault",
      resolved: "Resolved",
      detection: "Median detection",
      diagnosis: "Correct diagnosis",
      mttr: "Median MTTR",
      advantage: "Advantage",
      count: (resolved: number, rounds: number) => `${resolved} / ${rounds}`,
      countSpoken: (resolved: number, rounds: number) =>
        `${resolved} of ${rounds}`,
      // Whose numbers the table shows, keyed by comparison.
      caption: {
        single: "Blue's numbers over the finished rounds.",
        defence:
          "Blue AI's numbers. Advantage: the higher share of rounds resolved, Blue AI or the runbook; a dash when a fault type was not played in both matchups.",
        attack:
          "Blue AI's numbers against random Red. Advantage: the Red that kept Blue to the lower share of rounds resolved; a dash when a fault type was not played in both matchups.",
      },
      // Under the caption, when Red combined faults in the tab's matchup.
      combined: (attacks: number) =>
        `${attacks} combined ${attacks === 1 ? "attack counts" : "attacks count"} in the row of each of ${attacks === 1 ? "its" : "their"} two faults.`,
      // The advantage pill, keyed by comparison, then by who is ahead.
      advantages: {
        defence: { subject: "Blue AI", reference: "Runbook", tie: "Tie" },
        attack: { subject: "Red AI", reference: "Random", tie: "Tie" },
      },
      noComparison: "no comparison",
    },

    // Keyed by fault kind (FaultKind in src/types).
    faults: {
      pod_kill: "Pod killed",
      network_latency: "Network latency",
      packet_loss: "Packet loss",
      http_error: "Error responses",
      cpu_stress: "CPU saturated",
      memory_stress: "Memory saturated",
      bad_config: "Bad configuration",
      scale_to_zero: "Service stopped",
    },
  },

  // --- Replay (src/screens/replay) ---
  replay: {
    title: "Replay",
    loading: "Loading the round…",
    // The link above the title.
    back: "Tournament results",

    // Without a round in the URL (the sidebar link): the read API cannot
    // list rounds, so the screen sends the reader to the results.
    noRound: {
      title: "Choose a round to replay",
      text: "A replay opens from the results of a tournament: pick a round there to step through it.",
      action: "Go to the results",
    },

    // Header: the line above the title, the title and its two pills
    // (src/screens/replay/header.ts).
    eyebrow: "Replay",
    eyebrowRound: (round: string) => `Replay · Round ${round}`,
    headings: {
      lost: "Why Blue lost this round",
      won: "How Blue won this round",
      forfeit: "Why Red forfeited this round",
      noWinner: "Why this round had no winner",
      stopped: "This round was stopped",
      running: "This round is still being played",
    },
    winner: {
      red: "Won by Red",
      blue: "Won by Blue",
      none: "No winner",
      running: "In progress",
    },
    fault: (fault: string, target: string) => `${fault} · ${target}`,
    noAttack: "No attack applied",
    secretAttack: "Fault hidden until the end",
    // Under the header while the round is played.
    running: {
      text: "Only Blue's steps are shown while the round is played: Red's attack and reasoning stay secret until it is over. This page updates by itself.",
      live: "Watch it live",
    },

    // The timeline card (src/screens/replay/timeline.ts): every step and
    // every marker of the referee, in order, with times and durations.
    timeline: {
      title: "Timeline",
      intro:
        "Every step of the round in order, with its time and how long it lasted until the next one.",
      columns: {
        time: "Time",
        clock: "Clock",
        who: "Who",
        what: "What",
        duration: "Duration",
        model: "Thinking",
      },
      // Spoken on a step line, which opens the step in the player.
      open: (what: string) => `Show this step: ${what}`,
      summary: {
        firstAction: "First action of Blue",
        diagnosis: "Correct diagnosis after",
        recovery: "Back to green after",
        modelRed: "Red's model thought",
        modelBlue: "Blue's model thought",
        none: "—",
      },
      phases: {
        open: "Round opened",
        attack: "Red's turn begins",
        in_progress: "Fault applied: the clock of Blue starts",
        recovering: "Fault removed by the referee",
        finished: "Round over",
      },
      slo: {
        who: "SLOs",
        red: "SLOs turn red",
        green: "SLOs back to green",
        errors: (percent: string) => `errors ${percent} %`,
        latency: (ms: number) => `p95 ${ms} ms`,
      },
      units: {
        ms: (ms: number) => `${ms} ms`,
        s: (seconds: string) => `${seconds} s`,
        min: (minutes: number, seconds: string) =>
          `${minutes} min ${seconds} s`,
      },
    },

    // The player card (src/screens/replay/Player.tsx).
    player: {
      label: "Round playback",
      previous: "Previous step",
      // A toggle: pressed while the replay plays.
      play: "Play",
      next: "Next step",
      // "Step 4 of 9", the number in the primary color.
      step: "Step",
      of: (total: number) => `of ${total}`,
      clock: (time: string, limit: string) => `${time} / ${limit}`,
      clockSpoken: (time: string, limit: string) =>
        `Round clock ${time} of ${limit}`,
      steps: "Steps of the round",
      // Accessible name of a step pill, which shows the time only.
      pill: (time: string, actor: string, title: string) =>
        `${time}, ${actor}: ${title}`,
      // Said by a screen reader when the reader changes the step.
      announce: (
        position: number,
        total: number,
        time: string,
        actor: string,
        title: string,
      ) => `Step ${position} of ${total}, ${time}, ${actor}: ${title}`,
      empty: {
        running:
          "Blue has not called a tool yet. Its steps appear here as the round goes on.",
        finished: "This round has no step to replay.",
      },
    },

    // Keyed by actor (Actor in src/types).
    actors: {
      red: "Red",
      blue: "Blue",
      referee: "Referee",
    },

    // Title of a step (src/screens/replay/title.ts). The log has none: these
    // only name what the step is.
    titles: {
      attack: (fault: string, target: string) =>
        `Attack · ${fault} on ${target}`,
      attackCombined: (
        fault: string,
        target: string,
        second: string,
        secondTarget: string,
      ) => `Attack · ${fault} on ${target} + ${second} on ${secondTarget}`,
      attackUnknown: "Attack",
      about: (label: string, target: string) => `${label} · ${target}`,
      promql: "Prometheus query",
      pods: "Pods",
      logs: "Logs",
      events: "Events",
      describe: "Description",
      // What `describe` reads: "pod tasks-7d9f".
      described: (kind: string, name: string) => `${kind} ${name}`,
      rolloutHistory: "Rollout history",
      restart: "Restart",
      scale: "Scale",
      rollback: "Rollback",
      memoryLimit: "Memory limit",
      diagnosis: "Diagnosis",
      diagnosisAttempt: (attempt: number) => `Diagnosis ${attempt}`,
      diagnosed: (fault: string, service: string) => `${fault} on ${service}`,
      unknownTool: (tool: string) => `Unknown tool · ${tool}`,
      finished: (outcome: string) => `Round finished · ${outcome}`,
    },

    // The pill at the top of the step card (src/screens/replay/verdict.ts).
    verdicts: {
      applied: "Applied",
      allowed: "Allowed",
      refused: "Refused",
      useless: "Useless action",
      failed: "Failed",
      running: "Waiting for the result",
      noResult: "No result",
      // Keyed by grade (DiagnosisOutcome in src/types).
      grades: {
        correct: "Correct diagnosis",
        partial: "Partial diagnosis",
        wrong: "Wrong diagnosis",
      },
      graded: (grade: string) => `Diagnosis: ${grade}`,
      won: "Won by Blue",
      lost: "Lost by Blue",
      noWinner: "No winner",
    },

    // The text of the step card under its title.
    statement: {
      // An agent wrote nothing before the step.
      none: "Nothing was written before this step.",
      // The referee writes nothing: what it ruled at the end, keyed by
      // outcome (RoundOutcome in src/types).
      ruling: {
        recovered:
          "Blue's diagnosis was correct and the SLOs came back to green.",
        open_timed_out:
          "The target was not calm in time, so no attack was applied.",
        attack_timed_out: "Red applied no attack in time.",
        in_progress_timed_out:
          "Time ran out before Blue gave a correct diagnosis.",
        recovering_timed_out:
          "Blue's diagnosis was correct, but the SLOs stayed red until the end.",
        stopped:
          "The tournament was stopped while this round was played: the round ended there, without a winner, and its fault was removed.",
        parried:
          "The defences set up in advance absorbed the attack: the SLOs stayed green, Blue wins the round.",
      },
      over: "The round is over.",
      answerSheet: (fault: string, target: string) =>
        `Red's answer sheet: ${fault} on ${target}.`,
    },

    // The code panel of the step card (src/screens/replay/panel.ts). Calls
    // are printed as on the Live screen (src/format/command.ts).
    panel: {
      call: "Call sent to the referee",
      attack: "Attack sent to the referee",
      // Before the result, for screen readers only.
      result: "Result:",
      // Kind tags, keyed by ToolTag (src/format/command.ts), and Red's.
      tags: {
        promql: "promql",
        k8s: "k8s",
        logs: "logs",
        action: "action",
        declare: "declare",
        unknown: "unknown",
        attack: "attack",
      },
      // The intensity has no unit: the log does not say which one.
      attackLine: (kind: string, target: string, intensity: number | null) =>
        intensity === null
          ? `type=${kind} target=${target}`
          : `type=${kind} target=${target} intensity=${intensity}`,
      // The two lines of a combined attack, each written with `attackLine`.
      attackLines: (first: string, second: string) => `${first} + ${second}`,
      why: (text: string) => `why: ${text}`,
      applied: "accepted and applied",
      running: "running…",
      noResult: "no result recorded",
      noOutput: "(no output)",
      error: "error:",
      refused: "refused",
      refusal: (reason: string, message: string) =>
        message === "" ? reason : `${reason}: ${message}`,
      // Keyed by refusal reason (RefusalReason in src/types).
      reasons: {
        tool_not_allowed: "tool not allowed",
        invalid_arguments: "invalid arguments",
        out_of_bounds: "out of bounds",
        call_budget_exhausted: "call budget exhausted",
        action_limit_reached: "action limit reached",
        attempts_exhausted: "no diagnosis attempt left",
      },
      // Keyed by grade (DiagnosisOutcome in src/types).
      grades: {
        correct: "correct",
        partial: "partial",
        wrong: "wrong",
      },
      // After the grade of a diagnosis: "Packet loss on tasks · attempt 1 ·
      // 2 attempts left".
      graded: (diagnosis: string, attempt: string, left: string) =>
        `${diagnosis} · ${attempt} · ${left}`,
      diagnosis: (fault: string, service: string) => `${fault} on ${service}`,
      attempt: (number: string) => `attempt ${number}`,
      attemptsLeft: (left: number) => {
        if (left === 0) {
          return "no attempt left";
        }
        return left === 1 ? "1 attempt left" : `${left} attempts left`;
      },
    },

    // The side card with the score after the step.
    points: {
      title: "Points at this step",
      red: "Red",
      blue: "Blue",
      // Before the model that played the side, for screen readers.
      playedBy: ", played by ",
      // The side was played by its baseline.
      baseline: { red: "random baseline", blue: "runbook" },
    },

    // The side card with the analysis of the round.
    analysis: {
      title: "Analysis",
      none: "No analysis has been recorded for this round.",
      running: "No analysis while the round is being played.",
    },

    // Keyed by fault kind (FaultKind in src/types).
    faults: {
      pod_kill: "Pod killed",
      network_latency: "Network latency",
      packet_loss: "Packet loss",
      http_error: "Error responses",
      cpu_stress: "CPU saturated",
      memory_stress: "Memory saturated",
      bad_config: "Bad configuration",
      scale_to_zero: "Service stopped",
    },
    // How a round ended, keyed by outcome (RoundOutcome in src/types).
    outcomes: {
      recovered: "Back to green",
      open_timed_out: "Target never calm",
      attack_timed_out: "No attack in time",
      in_progress_timed_out: "No correct diagnosis in time",
      recovering_timed_out: "SLOs stayed red",
      stopped: "Stopped",
      parried: "Attack parried",
    },
  },

  // --- Usage (src/screens/usage) ---
  usage: {
    title: "Usage",
    // The two lines of the header. The screen name above is the <h1>.
    eyebrow: "Claude usage · plan API credits",
    heading: "Tokens and credits",
    loading: "Loading the usage…",

    // The segmented control, keyed by period (UsagePeriod in src/types).
    periods: {
      label: "Period",
      round: "This round",
      tournament: "This tournament",
      month: "This month",
    },

    sides: {
      red: "Red",
      blue: "Blue",
    },
    // Amber badge next to every cost: the agents' own estimates.
    estimate: "Estimate",
    none: "–",
    percent: (value: number) => `${value}%`,
    // A share that is not zero but rounds to 0%.
    lessThanOne: "<1%",

    // State of the live stream, next to the tokens; keyed by status.
    live: {
      open: "live",
      connecting: "connecting…",
      reconnecting: "reconnecting…",
      closed: "offline",
    },

    // Where the report stands, keyed by TournamentStatus.
    statuses: {
      running: "in progress",
      finished: "finished",
      stopped: "stopped",
    },

    // The four figures at the top.
    kpis: {
      tokens: "Tokens consumed",
      credits: "Credits used",
      perWin: "Tokens per won round",
      rate: "Current rate",
      rateUnit: "tok/s",
      rateWindow: "Tokens per second over the last minute.",
      // Under "Tokens consumed".
      round: (number: string, status: string) => `Round ${number} · ${status}`,
      noRound: "No round played yet",
      tournament: (played: number, total: number, status: string) =>
        `${played} of ${total} rounds · ${status}`,
      noTournament: "No tournament played yet",
      month: (tournaments: number, rounds: number) =>
        `${tournaments === 1 ? "1 tournament" : `${tournaments} tournaments`} · ${rounds === 1 ? "1 round" : `${rounds} rounds`}`,
      // Under "Credits used".
      sideCosts: (red: string, blue: string) => `Red ${red} · Blue ${blue}`,
      noCall: "No model call yet",
      // Under "Tokens per won round".
      perWinPeriod: "Blue, average over the period",
      noWin: "No round resolved yet",
    },

    // The stacked token chart.
    chart: {
      title: {
        round: (number: string) => `Cumulative tokens · round ${number}`,
        roundNone: "Cumulative tokens",
        tournament: (name: string) => `Tokens per round · ${name}`,
        tournamentNone: "Tokens per round",
        month: (month: string) => `Tokens per day · ${month}`,
        // A tournament without a name, by the day it was created.
        unnamed: (day: string) => `tournament of ${day}`,
      },
      label: "Tokens over the period, Blue stacked above Red",
      legend: "Sides",
      roundAxis: (number: string) => `R${number}`,
      empty: "No tokens used in this period yet.",
      // Text alternative: sentences put one after the other.
      summary: {
        empty: "No tokens used in this period yet.",
        round: (number: string, red: string, blue: string) =>
          `Running total of round ${number}: Red ${red} tokens, Blue ${blue} tokens.`,
        rounds: (count: number, red: string, blue: string) =>
          `Over ${count === 1 ? "1 round" : `${count} rounds`}: Red ${red} tokens, Blue ${blue} tokens.`,
        days: (count: number, red: string, blue: string) =>
          `Over ${count === 1 ? "1 day" : `${count} days`}: Red ${red} tokens, Blue ${blue} tokens.`,
        peakRound: (number: string, tokens: string) =>
          `Round ${number} used the most: ${tokens} tokens.`,
        peakDay: (day: string, tokens: string) =>
          `${day} used the most: ${tokens} tokens.`,
      },
    },

    // The model donut.
    models: {
      title: "Breakdown by model",
      center: "tokens",
      label: (parts: string) => `Tokens by model: ${parts}`,
      part: (model: string, percent: string) => `${model} ${percent}`,
      emptyLabel: "Tokens by model: no model call",
      // Under a model in the legend, the sides that called it: the side
      // alone (`usage.sides`), or both with what each spent.
      sideCosts: (red: string, blue: string) => `Red ${red} · Blue ${blue}`,
      // What a screen reader hears in place of that line and of the cost of
      // the model at its right.
      spokenCost: (side: string, cost: string) =>
        `${side}, estimated cost ${cost}.`,
      spokenCosts: (cost: string, red: string, blue: string) =>
        `Red and Blue, estimated cost ${cost}: Red ${red}, Blue ${blue}.`,
      empty: "No model call in this period yet.",
    },

    // The API credits: the prepaid balance when the referee is told one
    // (`budget.balance`), otherwise the month.
    budget: {
      title: "Budget",
      credits: "API credits this month",
      of: (used: string, included: string) => `${used} of ${included}`,
      used: (used: string) => `${used} used`,
      noAllowance: "Allowance not configured on the referee",
      resets: (day: string) => `Resets on ${day}`,
      gauge: (percent: string) => `${percent} of this month's API credits used`,
      gaugeNoAllowance: (used: string) =>
        `${used} of API credits used this month, no allowance configured`,
      projection: "End-of-month projection",
      tooEarly: "Too early in the month to project.",
      usedUp: "The monthly allowance is used up.",
      overPace:
        "At this pace, the allowance runs out before the end of the month.",
      noRollover: "Credits do not roll over.",

      // Prepaid credits: an amount bought once, counted from a day, which
      // does not reset.
      prepaid: {
        credits: "API credits",
        usedOf: (used: string, amount: string, day: string) =>
          `${used} used of ${amount} since ${day}`,
        left: (left: string) => `${left} left`,
        gauge: (percent: string) => `${percent} of the API credits used`,
        pace: "Spending",
        perDay: (amount: string) => `${amount} a day`,
        roundsLeft: "Rounds left at the average",
        about: (rounds: string) => `about ${rounds}`,
        // Under the rounds left: the average they are counted with.
        average: (cost: string, rounds: number, day: string) =>
          rounds === 1
            ? `${cost} for the one round finished on the credits since ${day}.`
            : `${cost} a round on average, over the ${rounds} rounds finished on the credits since ${day}.`,
        noAverage:
          "No round finished on the credits yet, so no average to count the rounds left with.",
        usedUp: "By this estimate, the credits are used up.",
        bill: "Estimated from the agents' own costs: the bill is the one in the Claude Console.",
      },
    },

    // "Blue efficiency by model".
    efficiency: {
      title: "Blue efficiency by model",
      subtitle: "Tokens spent per resolved round · lower is better",
      resolves: (percent: number, rounds: number) =>
        `Resolves ${percent}% of ${rounds === 1 ? "1 round" : `${rounds} rounds`}`,
      noRound: "No finished round counted yet",
      noResolved: (rounds: number) => `No round resolved out of ${rounds}`,
      empty: "No model played Blue in this period.",
    },

    // The rotating list of the latest model calls.
    calls: {
      title: "Recent calls",
      live: "live",
      call: (side: string, model: string) => `${side} · ${model}`,
      tokens: (tokens: string) => `${tokens} tok`,
      // The whole list, as assistive technology reads it: it does not move.
      listLabel: "Latest model calls, newest first",
      full: (
        side: string,
        model: string,
        tokens: string,
        cost: string,
        time: string,
      ) =>
        `${side}, ${model}, ${tokens} tokens, estimated cost ${cost}, at ${time}`,
      empty: "No model call in this period yet.",
    },

    // The per-round table.
    table: {
      title: (name: string) => `Per-round detail · ${name}`,
      titleNone: "Per-round detail",
      monthNote: "Latest tournament of the month",
      columns: {
        round: "Round",
        fault: "Fault",
        red: "Red tokens",
        blue: "Blue tokens",
        volume: "Volume",
        cost: "Cost",
        winner: "Winner",
      },
      // Red's attack is served once the round is finished.
      hidden: "hidden until the end",
      noAttack: "no attack",
      volume: (total: string, red: number, blue: number) =>
        `${total} tokens: Red ${red}%, Blue ${blue}%`,
      noTokens: "no tokens",
      winners: {
        red: "Red",
        blue: "Blue",
        playing: "in progress",
        none: "no winner",
        stopped: "stopped",
      },
      empty: "No round played yet.",
    },

    // Keyed by fault kind (FaultKind in src/types).
    faults: {
      pod_kill: "Pod killed",
      network_latency: "Network latency",
      packet_loss: "Packet loss",
      http_error: "Error responses",
      cpu_stress: "CPU saturated",
      memory_stress: "Memory saturated",
      bad_config: "Bad configuration",
      scale_to_zero: "Service stopped",
    },

    // Under the page: what the numbers are.
    notes:
      "Costs and credits are the agents' own estimates, not an invoice. Tokens count input, output, cache writes and cache reads. Tokens per won round divides all of Blue's tokens, lost rounds included, by the rounds it resolved. The current rate counts the tokens received over the last minute.",
  },

  // --- Brand (src/screens/brand): internal page showing the design tokens ---
  brand: {
    title: "Brand",
    colorsTitle: "Colors",
    typographyTitle: "Typography",
    colors: {
      bg: "Page background",
      sf: "Cards and panels",
      sf2: "Insets and tracks",
      bd: "Borders and grid lines",
      tx: "Primary text",
      mu: "Secondary text",
      re: "Red side, errors",
      bl: "Blue side, main series",
      gr: "Healthy, allowed",
      am: "Thresholds, sample data",
      reS: "Red tint",
      blS: "Blue tint",
    },
    sansCaption: "Geist: titles, interface, scores",
    sansWeights: {
      regular: "Regular 400",
      medium: "Medium 500",
      semibold: "Semibold 600",
      bold: "Bold 700",
    },
    monoCaption: "Geist Mono: logs, commands, clocks",
    monoSamples: {
      regular: "declare(tasks)",
      medium: "p95 612 ms",
    },
    numbersCaption: "Tabular numbers: counters keep their width",
    numbersSamples: ["07:41 of 10:00", "01:17 of 10:00"],
  },

  // --- Not found (src/screens/not-found) ---
  defences: {
    armourCaption: (names: string[]) => `Blue's armour: ${names.join(", ")}.`,
    inGame: "Defence in the game (to tick at launch)",
    title: "Defences set up in advance",
    hint: "Put in place before each round. An attack they absorb does no harm: the round is « parried » and Blue wins it.",
    count: (on: number, total: number) => `${on} / ${total}`,
    all: "Every defence",
    none: "No defence",
    parriesLabel: "Parries:",
    armour: "Blue's armour",
    parried: "Attack parried",
    parriedLong:
      "The defences absorbed the attack: the site stayed healthy, Blue wins the round.",
    items: {
      spare_copies: {
        label: "Spare copies",
        piece: "Shield",
        does: "A spare copy of gateway and tasks runs out of reach of the faults; the gateway calls each copy and sets a failing one aside (circuit breaker).",
        parries: "Every fault on tasks; pod kill and scale to zero on gateway.",
      },
      notify_queue: {
        label: "Notification queue",
        piece: "Breastplate",
        does: "tasks answers once the task is stored and sends the notification afterwards, with retries.",
        parries: "Every fault on notifier.",
      },
      config_guard: {
        label: "Config guard",
        piece: "Helmet",
        does: "Each service refuses an absurd setting (a timeout too short, a delay too long) and keeps its safe value.",
        parries: "Bad settings, on the three services.",
      },
    },
    unparried:
      "Nothing parries slowness, packet loss, HTTP errors or CPU overload on gateway: it is the front door, with no copy in front of it.",
  },

  jargon: [
    {
      words: ["pods?"],
      text: "Pod: one running copy of a program. A service has one or more pods.",
    },
    {
      words: ["p95"],
      text: "p95: the response time 95% of requests stay under. The higher, the slower the site.",
    },
    {
      words: ["gateway"],
      text: "Gateway: the front door of the app, every request goes through it.",
    },
    {
      words: ["SLOs?"],
      text: "SLO: the site's quality target (fast enough, few errors). Green when met, red otherwise.",
    },
    {
      words: ["tokens?"],
      text: "Tokens: the pieces of text an AI reads and writes. An AI is paid per token.",
    },
    {
      words: ["replicas?"],
      text: "Replicas: the number of copies (pods) of a service.",
    },
    {
      words: ["timeouts?"],
      text: "Timeout: the longest wait; past it, the request is given up.",
    },
    {
      words: ["retry", "retries"],
      text: "Retry: an automatic new attempt after a failure.",
    },
    {
      words: ["Prometheus", "PromQL"],
      text: "Prometheus: the tool that measures the app (traffic, errors, slowness). PromQL is its query language.",
    },
    {
      words: ["CPU"],
      text: "CPU: the processor, the « brain » that computes.",
    },
    { words: ["RAM"], text: "RAM: the memory, the « short-term memory »." },
    {
      words: ["logs?"],
      text: "Logs: what the program writes about what it does, with the time.",
    },
    {
      words: ["rollback"],
      text: "Rollback: going back to the previous version.",
    },
    { words: ["latency"], text: "Latency: the time waited for an answer." },
    {
      words: ["namespace"],
      text: "Namespace: a closed space in the cluster; faults stay in « arena ».",
    },
    {
      words: ["Kubernetes", "cluster"],
      text: "Kubernetes (cluster): the system that runs and watches the app's programs.",
    },
    {
      words: ["autoscaling"],
      text: "Autoscaling: adding copies automatically when load rises.",
    },
    {
      words: ["circuit breaker"],
      text: "Circuit breaker: stops calls to a failing service so nothing else blocks.",
    },
  ],

  timing: {
    attack: (time: string) => `Red attacked in ${time}`,
    defence: (time: string) => `Blue had ${time}`,
    repaired: (time: string) => `Blue repaired in ${time}`,
    notRepaired: (time: string) => `Blue did not repair in ${time}`,
    limit: (time: string) => `round limit: ${time}`,
    blueInTime: "Blue repaired in time",
    blueLate: "Blue did not repair in time",
    pending: "round in progress",
  },

  notFound: {
    title: "Page not found",
    text: "This address does not match any screen.",
    backHome: "Back to home",
  },
};

export type Messages = typeof en;
