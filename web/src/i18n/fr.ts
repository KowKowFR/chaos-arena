// The French strings of the UI, the language it ships in. `en.ts` is the
// reference shape: this object is typed against it, so every key added there
// needs its French value here, and a key that exists only here is an error.
//
// Tone: plain, direct French for SRE engineers. Terms they use as is stay in
// English ("SLO", "pod", "rollback", "runbook", "tokens", "p95"), as do the
// product names (Chaos Arena, Red, Blue, model names). Same layout as
// `en.ts`: one section per screen.
import type { Messages } from "./en.ts";
import { locale, plural } from "./locale.ts";

/** "12 345": a count written the French way. */
const count = (value: number) => value.toLocaleString(locale);

/**
 * Ends a sentence on `text`: an abbreviation that already ends with a period
 * ("8 déc.") takes no second one.
 */
const endSentence = (text: string) => (text.endsWith(".") ? text : `${text}.`);

/** "62 %": French puts a no-break space before the percent sign. */
const pct = (value: string | number) => `${value}\u00a0%`;

const FAULTS = {
  pod_kill: "Pod tué",
  network_latency: "Latence réseau",
  packet_loss: "Perte de paquets",
  http_error: "Réponses en erreur",
  cpu_stress: "CPU saturé",
  memory_stress: "Mémoire saturée",
  bad_config: "Mauvaise configuration",
  scale_to_zero: "Service arrêté",
};

const REFUSAL_REASONS = {
  tool_not_allowed: "outil non autorisé",
  invalid_arguments: "arguments invalides",
  out_of_bounds: "hors limites",
  call_budget_exhausted: "budget d'appels épuisé",
  action_limit_reached: "limite d'actions atteinte",
  attempts_exhausted: "plus aucune tentative de diagnostic",
};

const GRADES = {
  correct: "correct",
  partial: "partiel",
  wrong: "faux",
};

const attemptsLeft = (left: number) => {
  if (left === 0) {
    return "plus aucune tentative";
  }
  return left === 1 ? "1 tentative restante" : `${left} tentatives restantes`;
};

export const fr: Messages = {
  app: {
    name: "Chaos Arena",
    tagline:
      "Red injecte des pannes, Blue les répare, l'arbitre compte les points.",
  },

  punctuation: {
    colon: " : ",
  },

  theme: {
    darkToggle: "Thème sombre",
    switchToDark: "Mode sombre",
    switchToLight: "Mode clair",
  },

  nav: {
    label: "Principale",
    skipToContent: "Aller au contenu",
    newMatch: "Lancer un match",
    live: "Match en direct",
    tournaments: "Classement",
    replays: "Revoir une manche",
    usage: "Coûts",
    brand: "Charte",
    startMatch: "Lancer un match",
    glossary: "Lexique",
    attacks: "Attaques et parades",
    hints: {
      newMatch: "Choisir deux IA et démarrer",
      live: "Suivre la manche en cours",
      tournaments: "Qui gagne, qui est le meilleur",
      replays: "Le film d'une manche jouée",
      usage: "Ce que coûtent les IA",
      glossary: "Les mots techniques expliqués",
      attacks: "Chaque panne et comment la contrer",
    },
  },

  // The fight of the two characters (src/fight): Red and Blue act out the
  // round as a sport.
  fight: {
    title: "Le combat",
    label: (sport: string, caption: string) =>
      `Rouge contre Bleu, en ${sport}. ${caption}`,
    still: "Image fixe : ce navigateur n'a pas la 3D (WebGL désactivé).",
    loadFailed:
      "La 3D n'a pas pu se charger, souvent juste après une mise à jour du site.",
    drawFailed:
      "La 3D s'est arrêtée sur cet appareil : voici le dessin à la place.",
    reload: "Recharger la page",
    demo: "Combat de démonstration",
    sports: {
      boxing: "boxe anglaise",
      fencing: "escrime",
      mma: "MMA",
      hurdles: "saut de haies",
      golf: "golf",
    },
    redShort: "Rouge :",
    blueShort: "Bleu :",
    red: "Rouge · attaque",
    blue: "Bleu · défense",
    faults: { ...FAULTS },
    callouts: {
      damage: (what: string) => `Dégâts : ${what}`,
      slow: (latency: string) => `réponses en ${latency}`,
      errors: (percent: string) => `${percent} % d'erreurs`,
      launched: "Panne lancée (encore secrète)",
      parried: "Panne trouvée : l'attaque est levée",
      fault: (fault: string, service: string) =>
        `Panne : ${fault} sur ${service}`,
      refused: "Action refusée par l'arbitre",
      theApp: "l'appli",
      takesHit: "Encaisse : le site ralentit",
      repaired: "Appli réparée ✓",
      tooLate: "Pas réparé à temps",
      diagnosis: {
        correct: "Diagnostic juste ✓",
        partial: "Diagnostic à moitié juste",
        wrong: "Diagnostic faux ✗",
      },
      tools: {
        promql: () => "Mesure le trafic (Prometheus)",
        pods: (service: string) => `Liste les pods de ${service}`,
        logs: (service: string) => `Lit les journaux de ${service}`,
        events: (service: string) => `Lit les événements de ${service}`,
        describe: (service: string) => `Inspecte ${service}`,
        rollout_history: (service: string) =>
          `Regarde les déploiements de ${service}`,
        restart: (service: string) => `Redémarre ${service}`,
        scale: (service: string) => `Change le nombre de copies de ${service}`,
        rollback: (service: string) =>
          `Revient à la version d'avant de ${service}`,
        set_memory_limit: (service: string) =>
          `Change la mémoire de ${service}`,
        declare: () => "Annonce son diagnostic",
        other: (service: string) => `Agit sur ${service}`,
      },
    },
    body: {
      open: "Voir dans le corps humain",
      close: "Revenir au combat",
      hint: "Clique sur les bonshommes pour voir l'appli comme un corps humain.",
      title: "L'appli comme un corps humain",
      intro:
        "Chaque partie de l'appli de démo est un organe. Rouge rend un organe malade, Bleu est le système immunitaire qui le soigne.",
      secret:
        "L'organe touché reste secret jusqu'à la fin de la manche : on ne voit que les symptômes.",
      healthy: "Fonctions vitales normales : le corps va bien.",
      hit: (organ: string) => `Organe touché : ${organ}`,
      healing: "Bleu, le système immunitaire :",
      drawers: "Les tiroirs de souvenirs s'ouvrent : Bleu lit les journaux.",
      symptoms: {
        slow: "Les nerfs transmettent lentement : le site répond lentement.",
        pain: "Douleur et fièvre : des requêtes échouent.",
      },
      care: {
        pulse: "prend le pouls (mesures Prometheus)",
        exam: "examine les cellules (les pods)",
        episodes: "rappelle les derniers événements vécus",
        memories: "ouvre les tiroirs de souvenirs (les journaux)",
        dnaHistory: "relit l'histoire de l'ADN (les déploiements)",
        sleep: "fait dormir l'organe pour qu'il récupère (redémarrage)",
        regrow: "fait repousser des cellules (plus de copies)",
        dnaRepair: "répare l'ADN (retour à la version d'avant)",
        moreMemory: "agrandit la mémoire à court terme (limite de mémoire)",
        refused: "son geste est refusé par l'arbitre",
        other: "soigne l'appli",
      },
      diagnosis: {
        correct: "a trouvé la maladie ✓",
        partial: "a trouvé une partie de la maladie",
        wrong: "s'est trompé de maladie",
      },
      legendTitle: "Le corps ↔ l'informatique",
      columns: {
        body: "Corps humain",
        it: "Dans l'appli",
        role: "Ce que ça fait",
      },
      organs: {
        brain: {
          body: "Cerveau",
          it: "Processeur (CPU)",
          role: "Traite les informations et décide",
          fault: "CPU saturé : le cerveau surchauffe",
        },
        shortMemory: {
          body: "Mémoire à court terme",
          it: "Mémoire vive (RAM)",
          role: "Garde les informations le temps du travail",
          fault: "Mémoire saturée : il oublie et ralentit",
        },
        longMemory: {
          body: "Mémoire à long terme",
          it: "Base de données (PostgreSQL)",
          role: "Conserve les informations",
          fault: "",
        },
        nerves: {
          body: "Système nerveux",
          it: "Réseau",
          role: "Transmet les messages entre les organes",
          fault:
            "Latence : les nerfs ralentissent · Perte de paquets : des signaux se perdent",
        },
        skin: {
          body: "Peau",
          it: "Gateway (porte d'entrée)",
          role: "Protège et reçoit tout ce qui vient de l'extérieur",
          fault: "",
        },
        cells: {
          body: "Organes et cellules",
          it: "Services et pods",
          role: "Font le travail de l'appli",
          fault:
            "Pod tué : un organe s'arrête · Service arrêté : un organe absent · Erreurs : l'organe rejette",
        },
        dna: {
          body: "ADN",
          it: "Configuration et code",
          role: "Les instructions de fonctionnement",
          fault: "Mauvaise configuration : ADN altéré",
        },
        vitals: {
          body: "Fonctions vitales (pouls)",
          it: "Supervision et SLO",
          role: "Surveille que tout va bien ; les alertes sont la douleur et la fièvre",
          fault: "",
        },
      },
      extras: [
        {
          body: "Système immunitaire",
          it: "Bleu, l'agent de défense",
          role: "Détecte la maladie et la soigne",
        },
        {
          body: "Sommeil",
          it: "Redémarrage",
          role: "Récupérer et repartir sur de bonnes bases",
        },
        {
          body: "Souvenirs",
          it: "Journaux (logs)",
          role: "Ce qui s'est passé, avec l'heure (horodatage)",
        },
        {
          body: "Souvenirs de douleur",
          it: "Journaux d'erreurs",
          role: "Les échecs vécus",
        },
        {
          body: "Oubli progressif",
          it: "Rotation des journaux",
          role: "Les vieux souvenirs s'effacent",
        },
      ],
    },
    advice: {
      title: "Comment mieux se défendre",
      inGame: {
        parried: "Les parades cochées pour ce match ont absorbé cette attaque.",
        tick: (names: string[]) =>
          `Dans le jeu : cocher ${names.map((name) => `« ${name} »`).join(" ou ")} dans « Lancer un match ».`,
      },
      counter: "Ce qui aurait contré l'attaque",
      why: "Pourquoi l'IA ne l'a pas fait",
      kinds: {
        rule: "Règle du jeu",
        mistake: "Erreur de l'IA",
        fine: "Bien joué",
      },
      counters: {
        pod_kill:
          "Plusieurs copies du service (replicas) et une sonde de santé : un pod tué est remplacé sans coupure.",
        network_latency:
          "Des délais d'attente courts (timeouts) et de nouvelles tentatives côté gateway, avec une alerte sur la latence.",
        packet_loss:
          "De nouvelles tentatives automatiques (retries) espacées, et une alerte sur le taux d'erreurs.",
        http_error:
          "Un disjoncteur (circuit breaker) et des retries sur les erreurs, avec une alerte sur le taux d'erreurs.",
        cpu_stress:
          "Des réservations et limites de CPU, et l'ajout automatique de copies quand la charge monte (autoscaling).",
        memory_stress:
          "Une limite de mémoire adaptée et l'autoscaling, pour qu'un pod saturé soit remplacé tout de suite.",
        bad_config:
          "Vérifier la configuration avant de la déployer, et revenir en arrière automatiquement si le service se dégrade.",
        scale_to_zero:
          "Un nombre minimum de copies imposé, et une alerte dès qu'un service n'a plus aucun pod.",
      },
      rule: "Dans l'arène, Bleu ne peut que chercher et réparer (redémarrer, changer le nombre de copies, revenir en arrière, changer la mémoire). Il n'a pas le droit de renforcer l'appli à l'avance. En mode Standard l'arbitre retire la panne dès que le diagnostic est juste ; en mode Max Bleu doit la réparer lui-même.",
      allAttacks: "Toutes les attaques et leurs parades",
      ineffective:
        "L'attaque n'a presque pas fait de dégâts : l'appli a tenu toute seule.",
      found: "Bleu a trouvé la bonne panne : pas d'erreur de sa part.",
      foundAfter: (seconds: number) =>
        `Bleu a trouvé la bonne panne, mais l'appli a souffert ${seconds} s avant la réparation.`,
      idle: "Bleu n'a rien tenté pendant la manche.",
      missed: "Bleu n'a pas repéré que l'appli souffrait.",
      noDiagnosis:
        "Bleu a vu le problème mais n'a pas trouvé la cause à temps.",
      wrong: (count: number) =>
        count === 1
          ? "Bleu a nommé une mauvaise panne."
          : `Bleu a nommé une mauvaise panne ${count} fois.`,
      partial: "Bleu n'a trouvé qu'une partie de la panne.",
      model: "L'analyse de la manche",
    },
    captions: {
      waiting: (sport: string) =>
        `Pas de manche en cours. Les deux IA s'échauffent (${sport}).`,
      preparing: (sport: string) =>
        `Rouge prépare son attaque (${sport}). Bleu attend, en garde.`,
      attack: (sport: string) =>
        `Rouge passe à l'attaque (${sport}) : une panne vient d'être lancée sur l'appli de démo.`,
      suffering: (sport: string) =>
        `Rouge touche (${sport}) : l'appli souffre, le site devient lent ou renvoie des erreurs.`,
      wrongGuess: (sport: string) =>
        `Bleu s'est trompé de diagnostic (${sport}) : il encaisse le coup.`,
      investigating: (sport: string) =>
        `Bleu enquête (${sport}) : il regarde les journaux et les mesures pour trouver la panne.`,
      counter: (sport: string) =>
        `Bleu a trouvé la panne et contre-attaque (${sport}) : l'appli revient au vert.`,
      blueWins: (sport: string) =>
        `Bleu a réparé l'appli à temps : il gagne la manche (${sport}).`,
      redWins: (sport: string) =>
        `Bleu n'a pas réparé à temps : Rouge gagne la manche (${sport}).`,
      draw: (sport: string) => `Manche terminée sans vainqueur (${sport}).`,
    },
  },

  guide: {
    label: "À quoi sert cette page",
    glossary: "Un mot pas clair ? Voir le lexique",
    screens: {
      "new-match":
        "Ici, tu choisis les deux IA qui vont s'affronter, une qui attaque (Rouge) et une qui défend (Bleu), puis tu lances le match.",
      live: "La manche qui se joue en ce moment : Rouge attaque l'appli de démo, Bleu cherche la panne et la répare. Les courbes montrent si le site va bien (vert) ou souffre (rouge).",
      results:
        "Le bilan des matchs : qui a gagné, quelle IA attaque le mieux et laquelle défend le mieux. Commence par le Classement, juste en dessous.",
      replay:
        "Revois une manche déjà jouée, étape par étape : ce que Rouge a cassé et comment Bleu l'a réparé.",
      usage:
        "Chaque question posée à une IA est payante. Ici, tu vois combien chaque match et chaque modèle ont coûté.",
    },
  },

  cluster: {
    ready: "Appli de démo",
    detail: "Le terrain de jeu des IA",
    sample: "Données d'exemple",
  },

  error: {
    title: "Une erreur est survenue",
    text: "Cet écran n'a pas pu s'afficher. Recharger la page règle généralement le problème.",
    reload: "Recharger la page",
    backHome: "Retour à l'accueil",
  },

  api: {
    loading: "Chargement…",
    stillTrying: "L'arbitre ne répond pas. Nouvelle tentative…",
    retry: "Réessayer",
    retrying: "Nouvelle tentative…",
    errors: {
      unreachable: {
        title: "L'arbitre est injoignable",
        text: "Rien n'a répondu à sa place. Vérifiez que l'arbitre tourne, puis réessayez.",
      },
      timeout: {
        title: "L'arbitre n'a pas répondu à temps",
        text: "La requête a été abandonnée. L'arbitre est peut-être occupé ou bloqué : réessayez dans un instant.",
      },
      server: {
        title: "L'arbitre a échoué",
        text: "Il n'a pas pu traiter la requête. La cause est dans ses logs, pas ici.",
      },
      not_found: {
        title: "Introuvable",
        text: "L'arbitre n'a rien à cette adresse. Il s'agit peut-être d'une autre version que cette application.",
      },
      rejected: {
        title: "L'arbitre a refusé la requête",
        text: "Il ne peut pas traiter la requête telle qu'elle a été envoyée.",
      },
      invalid_response: {
        title: "Réponse inattendue",
        text: "La réponse reçue n'est pas celle qu'attend cette application. Un autre serveur a peut-être répondu à la place de l'arbitre, ou les deux ne sont pas dans la même version.",
      },
      aborted: {
        title: "Requête annulée",
        text: "La requête a été annulée avant d'obtenir une réponse.",
      },
    },
    codes: {
      tournament_not_found: {
        title: "Ce tournoi n'existe pas",
        text: "L'arbitre ne connaît aucun tournoi avec cet identifiant. Le lien est peut-être erroné, ou ses données ont été réinitialisées.",
      },
      round_not_found: {
        title: "Cette manche n'existe pas",
        text: "L'arbitre ne connaît aucune manche avec cet identifiant. Le lien est peut-être erroné, ou ses données ont été réinitialisées.",
      },
      tournament_running: {
        title: "Un tournoi est déjà en cours",
        text: "L'arbitre joue un tournoi à la fois. Attendez la fin du tournoi en cours, ou suivez-le sur l'écran En direct.",
      },
      tournament_not_running: {
        title: "Ce tournoi n'est pas en cours",
        text: "Il a joué sa dernière manche : il n'y a plus rien à arrêter.",
      },
      series_full: {
        title: "Cette série est complète",
        text: "La série contient déjà autant de tournois que possible. Choisissez une autre série.",
      },
      invalid_config: {
        title: "La configuration a été refusée",
        text: "Elle enfreint une règle de l'arbitre, indiquée ci-dessous.",
      },
      unavailable: {
        title: "L'arbitre est indisponible",
        text: "Il ne peut pas traiter de requête pour l'instant, par exemple pendant son démarrage ou son arrêt. Réessayez dans un instant.",
      },
    },
    unknownOutcome: {
      title: "Pas de réponse de l'arbitre",
      text: "La requête est peut-être passée malgré tout : vérifiez l'écran En direct avant de la renvoyer.",
    },
    refereeSaid: (message: string) => `L'arbitre indique : ${message}`,
    staleSince: (reason: string, time: string) =>
      `${reason}. Affichage des données chargées à ${time}.`,
  },

  home: {
    title: "Accueil",
    sampleData: "Données d'exemple",
    hero: {
      logoLabel: "Logo Chaos Arena",
      live: "En direct",
      round: "Manche",
      blue: "Blue",
      red: "Red",
      titleLead: "Un modèle casse tout.",
      titleNext: "Un autre",
      verbs: ["répare.", "diagnostique.", "enquête.", "tient bon."],
      subtitle:
        "Chaos Arena fait s'affronter deux intelligences artificielles sur une petite appli web de démo. L'IA Rouge essaie de la casser, l'IA Bleue doit trouver la panne et la réparer. Le but : savoir quelle IA est la meilleure pour attaquer, et laquelle est la meilleure pour défendre.",
      setUpMatch: "Lancer un match",
      seeStandings: "Voir qui gagne",
      watchLive: "Voir le match en direct",
    },
    howItWorks: {
      eyebrow: "Comment ça marche",
      title: "Un match en 3 étapes",
      steps: [
        {
          name: "Tu choisis deux IA",
          text: "Une pour attaquer (Rouge), une pour défendre (Bleu). Par exemple Claude Opus contre Claude Haiku. Elles peuvent échanger les rôles à chaque manche.",
        },
        {
          name: "Rouge casse, Bleu répare",
          text: "Rouge provoque une panne sur l'appli de démo. Bleu doit s'en rendre compte, trouver ce qui ne va pas et le réparer, sans aide.",
        },
        {
          name: "On compte les points",
          text: "Chaque manche a un gagnant. Le classement montre quelle IA attaque le mieux et laquelle défend le mieux.",
        },
      ],
    },
    attacks: {
      eyebrow: "Attaques et parades",
      title: "Les pannes de Rouge, et comment les contrer",
      intro:
        "Chaque attaque que Rouge peut lancer sur l'appli de démo : ce qu'elle casse, ce qui l'aurait contrée à l'avance, et ce que Bleu doit faire quand rien n'a été prévu. Les attaques cochées dans « Lancer un match » sont celles que Rouge a le droit d'utiliser.",
      does: "Ce que ça casse",
      prevent: "Parade à mettre à l'avance",
      react: "Si rien n'a été prévu : la riposte de Bleu",
      rules:
        "En mode Standard, l'arbitre retire la panne dès que Bleu la nomme juste. En mode Max, la panne reste : Bleu doit réparer lui-même avant la fin du temps, sinon Rouge gagne. Les parades à l'avance ne sont pas encore jouables : elles arrivent dans une prochaine version.",
      faults: {
        pod_kill: {
          does: "Un pod (une copie du service) est tué net : les requêtes en cours échouent le temps qu'il revienne.",
          react:
            "Vérifier que le pod redémarre (liste des pods, événements) ; redémarrer le service s'il reste bloqué.",
        },
        network_latency: {
          does: "Le réseau d'un service est ralenti : chaque réponse met des centaines de millisecondes de plus.",
          react:
            "Mesurer la latence par service (Prometheus) pour trouver le lent, puis redémarrer ce service pour repartir d'un réseau sain.",
        },
        packet_loss: {
          does: "Une partie des messages réseau d'un service se perdent : des requêtes échouent ou traînent.",
          react:
            "Repérer le service dont le taux d'erreurs monte, lire ses journaux, puis le redémarrer.",
        },
        http_error: {
          does: "Un service répond par des erreurs (500) à une partie des requêtes.",
          react:
            "Trouver le service qui renvoie des 5xx dans les mesures, lire ses journaux, puis le redémarrer.",
        },
        cpu_stress: {
          does: "Le processeur d'un pod est saturé : le service répond, mais lentement.",
          react:
            "Repérer le pod au CPU au maximum, puis le redémarrer ou ajouter des copies du service.",
        },
        memory_stress: {
          does: "La mémoire d'un pod est remplie : il ralentit puis peut être tué par Kubernetes.",
          react:
            "Regarder la mémoire et les redémarrages du pod, puis augmenter sa limite de mémoire ou le redémarrer.",
        },
        bad_config: {
          does: "Une mauvaise valeur de configuration est déployée : le service démarre mais se comporte mal.",
          react:
            "Regarder l'historique des déploiements du service, puis revenir à la version d'avant (rollback).",
        },
        scale_to_zero: {
          does: "Le service est ramené à zéro copie : il n'existe plus, tout ce qui l'appelle échoue.",
          react:
            "Voir que le service n'a plus aucun pod, puis remettre son nombre de copies (scale).",
        },
      },
    },
    glossary: {
      eyebrow: "Lexique",
      title: "Les mots à connaître",
      intro:
        "Le site utilise quelques mots techniques. Les voici en une phrase.",
      terms: [
        {
          term: "Rouge (Red)",
          text: "L'IA qui attaque : elle choisit une panne pour casser l'appli.",
        },
        {
          term: "Bleu (Blue)",
          text: "L'IA qui défend : elle cherche la panne et la répare, comme une personne d'astreinte.",
        },
        {
          term: "Manche",
          text: "Une attaque et sa réparation, 10 minutes au plus. Un match (ou tournoi) en compte plusieurs.",
        },
        {
          term: "Appli de démo",
          text: "Un petit site de gestion de tâches qui sert de terrain de jeu. Ce n'est pas un vrai service.",
        },
        {
          term: "Arbitre",
          text: "Le programme qui applique les pannes, vérifie chaque action des IA et compte les points.",
        },
        {
          term: "SLO « au vert »",
          text: "L'objectif de qualité du site : il répond vite et sans erreur. Au vert, tout va bien ; au rouge, le site souffre.",
        },
        {
          term: "Latence p95",
          text: "Le temps de réponse de 95 % des visites. S'il monte, le site devient lent.",
        },
        {
          term: "Pod",
          text: "Un morceau de l'appli qui tourne sur le serveur. « Pod tué » : ce morceau s'arrête d'un coup.",
        },
        {
          term: "Cluster (Kubernetes)",
          text: "Le serveur qui fait tourner l'appli de démo et ses morceaux.",
        },
        {
          term: "Replay",
          text: "Le film d'une manche déjà jouée : ce que chaque IA a fait, étape par étape.",
        },
      ],
    },
    preview: {
      label: "Aperçu d'un match en direct",
      round: "manche",
      red: "Red",
      blue: "Blue",
      terminalActor: "blue",
      latency: "latence p95",
      latencyUnit: "ms",
      chartLabel: "La latence monte pendant l'attaque, puis redescend",
      watching: "surveille le p95 et les erreurs…",
      roundWon: "SLO au vert · manche gagnée",
    },
    stats: {
      label: "Chaos Arena en chiffres",
      faultTypes: "types de pannes au catalogue",
      rounds: "manches par tournoi",
      models: "modèles au choix, dont 4 Claude",
      clusterAccess: "accès direct au cluster pour une IA",
    },
    steps: {
      eyebrow: "Déroulé d'une manche",
      title: "Dix minutes. Six phases. Un vainqueur.",
      replay: "Revoir une manche",
      calm: {
        name: "Calme",
        text: "Trafic k6 régulier, tous les SLO au vert.",
      },
      attack: {
        name: "Attaque",
        text: "Red choisit une panne et la justifie.",
      },
      detection: {
        name: "Détection",
        text: "Blue doit remarquer seul que quelque chose cloche.",
      },
      repair: {
        name: "Réparation",
        text: "Investigation, action minimale, diagnostic.",
      },
      backToGreen: {
        name: "Retour au vert",
        text: "Diagnostic correct et SLO au vert, ou 10 minutes.",
      },
      reveal: {
        name: "Révélation",
        text: "Le corrigé secret de Red est dévoilé.",
      },
    },
    security: {
      eyebrow: "Sécurité",
      title: "Aucune IA ne touche au cluster.",
      text: "Red et Blue ne peuvent que demander. L'arbitre vérifie l'outil, les limites et le budget, puis exécute ou refuse. Tout est journalisé.",
      verdictsLabel: "Exemples de verdicts de l'arbitre",
      allowed: "autorisé",
      refused: "refusé",
      readOnly: "lecture seule",
      actionBudget: "1 action sur 4",
      forbiddenTool: "outil interdit",
      outOfBounds: "hors limites (1 à 5)",
    },
    builtWith: {
      title: "Construit avec",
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
      title: "Votre agent tient-il face au chaos ?",
      text: "Choisissez les modèles Claude et les règles, et laissez l'arène trancher.",
      setUpMatch: "Lancer un match",
    },
    footer: {
      about: "Chaos Arena · un projet d'apprentissage DevOps et IA",
      version: "v1",
    },
  },

  newMatch: {
    title: "Nouveau match",
    heading: "Composer l'affiche",
    intro:
      "Choisissez le cerveau de chaque camp, la connexion Claude et les règles.",
    loading: "Chargement des modèles et des connexions…",

    sides: {
      red: {
        title: "Red · attaque",
        kindLabel: "Joueur Red",
        ai: "Une IA choisit la panne qui fera le plus mal et justifie son choix.",
        baseline: "Adversaire de référence pour mesurer l'apport de Red IA.",
      },
      blue: {
        title: "Blue · défense",
        kindLabel: "Joueur Blue",
        ai: "L'agent d'astreinte évalué : il enquête par appels d'outils et rend un diagnostic.",
        baseline: "Adversaire de référence pour mesurer l'apport de Blue IA.",
      },
    },
    kinds: {
      ai: "IA",
      baseline: "Référence",
    },
    listTitles: {
      ai: "Modèle",
      baseline: "Adversaire de référence",
    },
    models: {
      "claude-opus-5-5": {
        badge: "Recommandé pour Blue",
        description:
          "Le plus fiable pour les investigations en plusieurs étapes",
      },
      "claude-sonnet-5-5": {
        badge: "Équilibré",
        description: "Rapide et solide, idéal pour Red",
      },
      "claude-haiku-5-5": {
        badge: "Le plus rapide",
        description: "Répond en quelques secondes, raisonnement plus court",
      },
      "claude-fable-5-2": {
        badge: "Max · Ultra",
        description: "Le plus puissant, pour les pannes les plus retorses",
      },
      "llama3.3": {
        badge: "Hors ligne",
        description: "Gratuit, mais appels d'outils moins fiables",
      },
    },
    notOffered: (connection: string) => `Non proposé sur ${connection}`,
    speed: {
      1: "Vitesse 1 sur 3",
      2: "Vitesse 2 sur 3",
      3: "Vitesse 3 sur 3",
    },
    baselines: {
      random: {
        name: "Red aléatoire",
        description: "Tire une panne au hasard",
      },
      runbook: {
        name: "Blue runbook",
        description: "Script à règles fixes, sans IA",
      },
    },
    baselineBadge: "Référence",

    connection: {
      title: "Connexion Claude",
      status: {
        connected: "Compte connecté",
        notConnected: "Non connecté",
      },
      unavailable: "Indisponible sur l'arbitre",
      modes: {
        api_credits: {
          name: "Crédits API du forfait",
          description:
            "Max et Ultra incluent des crédits API mensuels (100 $ sur Max). Clé API Console liée au forfait.",
          note: "Recommandé pour l'arène : les agents tournent avec une clé API, sans entamer vos limites d'usage Claude et Claude Code. Les crédits ne sont pas reportés d'un mois sur l'autre.",
        },
        claude_code_session: {
          name: "Session Claude Code (claude -p)",
          description:
            "Connecté avec votre compte : chaque appel compte dans les limites du forfait (session de 5 heures et hebdomadaire).",
          note: "Simple à mettre en place, mais un tournoi de 20 manches peut épuiser une session de 5 heures : à réserver aux tests courts.",
        },
        local_ollama: {
          name: "Ollama en local",
          description:
            "Aucun compte requis. Pratique pour développer sans rien dépenser.",
          note: "Utile en développement. Les résultats du tournoi ne seront pas comparables à ceux obtenus avec Claude.",
        },
      },
    },

    rules: {
      title: "Règles",
      rounds: "Manches",
      maxRoundDuration: "Durée max d'une manche",
      blueBudget: "Budget de Blue",
      budget: (toolCalls: number, actions: number) =>
        `${toolCalls} ${plural(toolCalls, "appel", "appels")} · ${actions} ${plural(actions, "action", "actions")}`,
      faults: "Pannes autorisées pour Red",
      faultCount: (allowed: number, total: number) => `${allowed} / ${total}`,
      lastFault: "Au moins une panne reste autorisée.",
      allFaults: "Tout cocher",
      mode: "Mode de jeu",
      presets: {
        max: {
          label: "Max",
          description:
            "Les deux camps à fond : Red peut lancer 2 pannes en même temps, à pleine puissance, sans les règles d'équilibre. L'arbitre ne répare plus : Bleu doit réparer lui-même avant la fin du temps, sinon Red gagne. Bleu a 50 appels et 8 actions.",
        },
        standard: {
          label: "Standard",
          description:
            "Les règles habituelles : jusqu'à 2 pannes à la fois, et une panne bien nommée par Bleu est retirée par l'arbitre.",
        },
        restricted: {
          label: "Restreint",
          description:
            "Une seule panne par manche, d'intensité douce, retirée par l'arbitre dès que Bleu la nomme. Pour découvrir le jeu.",
        },
        custom: {
          label: "À la carte",
          description: "Chaque règle se règle une par une ci-dessous.",
        },
      },
      maxFaults: "Pannes en même temps",
      intensity: "Puissance des pannes",
      intensities: { gentle: "Douce", full: "Pleine" },
      blueCalls: "Appels de Bleu",
      blueActions: "Actions de Bleu",
      refereeRepairs: {
        label: "L'arbitre retire la panne quand Bleu la nomme",
        description:
          "Désactivé : la panne reste en place et Bleu doit réparer lui-même ; l'arbitre ne nettoie qu'à la fin de la manche.",
      },
      relaxedPairs: {
        label: "Lever les règles d'équilibre",
        description:
          "Permet 2 pannes qui modifient un déploiement (sur 2 services) et la même panne deux manches de suite. Les règles qui empêchent une panne d'en cacher une autre restent.",
      },
      safety:
        "Toujours actif, quel que soit le mode : les pannes ne touchent que l'application de démo (espace arena), jamais l'arbitre, les agents, la base ou le serveur ; chaque manche a une durée max et toutes les pannes sont retirées à la fin.",
      alternateRoles: {
        label: "Alterner les rôles à chaque manche",
        description:
          "Le modèle de Red attaque dans les manches impaires et celui de Blue dans les manches paires. Chaque paire de manches utilise la même panne : les deux modèles sont comparés à armes égales.",
      },
      kinds: {
        pod_kill: { label: FAULTS.pod_kill, technique: "PodChaos" },
        network_latency: {
          label: FAULTS.network_latency,
          technique: "NetworkChaos delay",
        },
        packet_loss: {
          label: FAULTS.packet_loss,
          technique: "NetworkChaos loss",
        },
        http_error: { label: FAULTS.http_error, technique: "HTTPChaos abort" },
        cpu_stress: { label: FAULTS.cpu_stress, technique: "StressChaos CPU" },
        memory_stress: {
          label: FAULTS.memory_stress,
          technique: "StressChaos mémoire",
        },
        bad_config: { label: FAULTS.bad_config, technique: "variable erronée" },
        scale_to_zero: {
          label: FAULTS.scale_to_zero,
          technique: "replicas = 0",
        },
      },
    },

    units: {
      hours: (hours: string) => `${hours} h`,
      minutes: (minutes: string) => `${minutes} min`,
      seconds: (seconds: string) => `${seconds} s`,
    },

    summary: {
      label: "Récapitulatif du match",
      sides: { red: "Red :", blue: "Blue :" },
      versus: "contre",
      rounds: (rounds: number) =>
        `${rounds} ${plural(rounds, "manche", "manches")}`,
      duration: (duration: string) => `environ ${duration}`,
      noDuration: "durée non estimée",
      credits: (amount: string) => `environ ${amount} de crédits`,
      noCredits: "aucun crédit consommé",
      creditsUnknown: "crédits non estimés",
      estimate: "Estimation",
      launch: "Lancer le match",
      launching: "Lancement du match…",
    },

    problems: {
      sides: { red: "Red", blue: "Blue" },
      label: {
        name: (max: number) =>
          `Le nom du match ne doit pas être vide et doit compter au plus ${max} caractères.`,
        series: (max: number) =>
          `La série du match ne doit pas être vide et doit compter au plus ${max} caractères.`,
      },
      blankModel: (side: string) => `Choisissez un modèle pour ${side}.`,
      rounds: (rounds: number, min: number, max: number) =>
        `Un match compte de ${min} à ${max} manches, pas ${rounds}.`,
      roundDuration: "La durée max d'une manche doit être supérieure à zéro.",
      toolCalls: "Le budget de Blue doit permettre au moins un appel.",
      noFault: "Autorisez au moins une panne.",
      alternateRolesNeedModels:
        "Pour alterner les rôles, il faut une IA de chaque côté.",
      alternateRolesOddRounds: (rounds: number) =>
        `Pour alterner les rôles, il faut un nombre pair de manches, pas ${rounds}.`,
      unknownModel: (side: string, model: string) =>
        `${side} joue ${model}, un modèle que l'arbitre ne propose pas.`,
      noModel: (connection: string) =>
        `La connexion « ${connection} » ne propose aucun modèle : choisissez-en une autre.`,
      unavailable: (connection: string) =>
        `La connexion « ${connection} » est indisponible sur l'arbitre : choisissez-en une autre.`,
    },

    running: {
      title: "Un match est déjà en cours",
      text: "L'arbitre joue un match à la fois. Suivez le match en cours sur l'écran En direct, ou lancez celui-ci une fois qu'il sera terminé.",
      live: "Aller à l'écran En direct",
    },
    checkLive: "Vérifier l'écran En direct",
  },

  live: {
    story: {
      title: "Ce qui se passe",
      replayTitle: "La manche en mots simples",
      hint: "La manche en mots simples. « Détails » ouvre la vue technique sur ce moment-là.",
      empty: "Rien pour l'instant : la manche n'a pas encore commencé.",
      attack: "Rouge lance son attaque (elle reste secrète jusqu'à la fin).",
      details: "Détails",
      diagnosis: {
        correct: "Bleu annonce la bonne panne ✓",
        partial: "Bleu annonce une panne à moitié juste",
        wrong: "Bleu se trompe de panne ✗",
      },
    },
    view: {
      label: "Affichage",
      simple: "Simple",
      technical: "Technique",
      hint: "Simple : l'essentiel en mots de tous les jours. Technique : les commandes, les mesures et les coûts.",
    },
    title: "En direct",

    status: {
      connecting: {
        badge: "Connexion…",
        hint: "Ouverture du flux de l'arbitre.",
      },
      reconnecting: {
        badge: "Reconnexion…",
        hint: "Pas de connexion à l'arbitre. Nouvelle tentative en cours.",
        stale:
          "Pas de connexion à l'arbitre. Nouvelle tentative en cours ; vous voyez le dernier état reçu.",
      },
      waiting: {
        badge: "En attente",
        hint: "Connecté. Aucune manche n'a encore été ouverte.",
      },
      live: {
        badge: "En direct",
        hint: "",
      },
      finished: {
        badge: "Manche terminée",
        hint: "En attente de la manche suivante.",
      },
      stopped: {
        badge: "Arrêté",
        hint: "Le tournoi a été arrêté : aucune autre manche ne démarrera.",
        because: (reason: string) =>
          `Le tournoi a été arrêté : ${reason}. Aucune autre manche ne démarrera.`,
      },
    },
    stop: {
      button: "Arrêter le tournoi",
      confirm: {
        title: "Arrêter le tournoi ?",
        text: "La manche en cours se termine immédiatement comme arrêtée et sa panne est retirée du cluster. Aucune autre manche ne démarre, et un tournoi arrêté ne peut pas être repris.",
        cancel: "Continuer à jouer",
        confirm: "Arrêter maintenant",
        busy: "Arrêt en cours…",
      },
      done: "Le tournoi est arrêté.",
    },
    sample: {
      badge: "Données d'exemple",
      hint: "Une manche d'exemple jouée dans ce navigateur, pas par l'arbitre.",
    },
    round: (number: string) => `Manche ${number}`,
    noRound: "Aucune manche pour l'instant",

    timeline: {
      label: "Phases de la manche",
      segments: {
        calm: "Calme",
        attack: "Attaque",
        detection: "Détection",
        repair: "Réparation",
        recovery: "Retour au vert",
        reveal: "Révélation",
      },
      states: {
        done: "terminée",
        current: "phase en cours",
        upcoming: "pas encore atteinte",
        skipped: "sautée",
        unknown: "non reçue",
      },
      current: (name: string, position: number, total: number) =>
        `Phase en cours : ${name}, ${position} sur ${total}.`,
      none: "Aucune manche en cours.",
    },

    clock: {
      label: "Chrono de la manche",
      empty: "--:--",
      notStarted: "pas démarrée",
      elapsed: "écoulé",
      limit: (limit: string) => `sur ${limit}`,
    },

    score: {
      label: {
        red: "Red, score du tournoi",
        blue: "Blue, score du tournoi",
      },
      empty: "–",
      none: "pas encore de score",
    },

    rounds: {
      title: "Manches",
      tally: (blue: number, red: number) => `Blue ${blue}, Red ${red}`,
      empty: "Aucune manche jouée pour l'instant.",
      cell: (number: number, state: string) => `Manche ${number} : ${state}`,
      states: {
        red: "gagnée par Red",
        blue: "gagnée par Blue",
        playing: "en cours",
        no_winner: "sans vainqueur",
        unknown: "résultat non chargé",
        upcoming: "pas encore jouée",
      },
    },
    answerSheet: {
      label: "Le corrigé de Red",
      hidden: "masqué",
      reveal: "Dévoiler",
      revealHint: "Dévoilé à la fin de la manche.",
      none: "aucune attaque enregistrée",
      attack: (fault: string, target: string) => `${fault} · ${target}`,
      combined: (first: string, second: string) => `${first} + ${second}`,
      combinedLabel: "Attaque combinée : deux pannes à la fois",
    },
    faults: { ...FAULTS },

    placeholder: "Pas encore construit.",

    agents: {
      name: {
        red: "Red",
        blue: "Blue",
      },
      role: {
        red: "attaque",
        blue: "défense",
      },
      empty: "–",
      model: {
        label: "Modèle",
        unknown: "pas encore connu",
        swapped: "rôles inversés",
        slot: (slot: string) => `Joueur ${slot}`,
      },

      state: {
        connecting: "Connexion…",
        disconnected: "Déconnecté",
        no_round: "En attente d'une manche",
        waiting: "En attente",
        not_started: "Pas encore démarré",
        waiting_turn: "Attend son tour",
        thinking: "Réfléchit…",
        watching_impact: "Observe l'impact",
        waiting_result: "Attend le résultat",
        watching: "Surveille",
        investigating: (searches: number) =>
          `Enquête · ${searches} ${plural(searches, "recherche", "recherches")}`,
        repairing: "Répare",
        waiting_green: "Attend le retour au vert",
        won: "Manche gagnée",
        lost: "Manche perdue",
        no_winner: "Manche terminée · sans vainqueur",
      },

      terminal: {
        label: {
          red: "Raisonnement de Red",
          blue: "Raisonnement de Blue",
        },
        noRound: "Aucune manche en cours.",
        empty: "Rien d'écrit pour l'instant.",
        none: "Aucun raisonnement reçu.",
        dropped: "Les lignes précédentes ne sont plus affichées.",
        announce: (name: string, line: string) => `${name} : ${line}`,
        masked: "████████ ██████ ███ ███████",
        maskedLabel: "Masqué jusqu'à la fin de la manche.",
      },

      attack: {
        key: "attaque",
        pending: "pas encore envoyée",
        masked: "type=███████ target=██████",
        maskedLabel: "masquée jusqu'à la fin de la manche",
        none: "aucune enregistrée",
        revealed: (kind: string, target: string, intensity: number | null) =>
          intensity === null
            ? `type=${kind} target=${target}`
            : `type=${kind} target=${target} intensity=${intensity}`,
        refereeKey: "arbitre",
        accepted: "acceptée · dans les limites",
        whyKey: "pourquoi",
      },

      stats: {
        input: "Tokens en entrée",
        inputDetail: (fresh: string, written: string, read: string) =>
          `${fresh} nouveaux, ${written} écrits dans le cache de prompt, ${read} lus depuis ce cache`,
        output: "Tokens en sortie",
        toolCalls: "Appels d'outils",
        refused: (refused: number) =>
          `${refused} ${plural(refused, "refusé", "refusés")}`,
        actions: "Actions",
        attacks: "Attaques",
        thinking: "Réflexion",
        quota: (used: string, limit: string) => `${used} / ${limit}`,
        seconds: (seconds: string) => `${seconds} s`,
        minutes: (minutes: number, seconds: string) =>
          `${minutes} min ${seconds} s`,
        none: "rien pour l'instant",
      },

      cost: {
        label: "Coût de cette manche",
        estimate: "Estimation",
        spoken: (side: string) => `${side}, coût estimé de cette manche`,
      },
    },

    activity: {
      title: "Activité",
      log: {
        red: "Étapes de Red, les plus récentes en bas",
        blue: "Étapes de Blue, les plus récentes en bas",
      },
      steps: (steps: number) =>
        `${count(steps)} ${plural(steps, "étape", "étapes")}`,
      verdicts: {
        running: "en cours",
        allowed: "autorisé",
        refused: "refusé",
        failed: "échoué",
        missing: "sans résultat",
      },
      reasonLabel: "Pourquoi",
      commandLabel: "Commande",
      resultLabel: "Résultat",
      points: (side: string, points: string) => `${side} ${points}`,
      pointsLabel: "Points",
      costLabel: "Coût du modèle depuis l'étape précédente, estimé",
      declaration: {
        title: "Diagnostic déclaré",
        claim: (fault: string, service: string) => `${fault} sur ${service}`,
        evidence: "Indices",
        noReason: "Aucune raison écrite avant la déclaration.",
        basedOn: "D'après",
        noObservation: "Aucune observation depuis la déclaration précédente.",
        more: (more: number) =>
          more === 1
            ? "et 1 observation antérieure"
            : `et ${count(more)} observations antérieures`,
        grade: "Note",
        awaiting: "en attente de l'arbitre",
      },
      thought: {
        label: "Réflexion",
        latest: "Derniers mots",
      },
      sealed: {
        observe: "Observe le cluster",
        act: "Agit sur le cluster",
        status: {
          running: "en cours",
          done: "terminé",
          refused: "refusé",
        },
        thinking: "Réflexion",
        hidden:
          "Commandes, raisons et résultats sont révélés à la fin de la manche.",
        masked: "████████ ██████ ███ ███████",
        maskedLabel: "masqué jusqu'à la fin de la manche",
      },
      attack: {
        title: "Attaque lancée",
        pending: "Choisit son attaque",
        masked: "type=███████ target=██████",
        maskedLabel: "panne et cible masquées jusqu'à la fin de la manche",
        why: "Pourquoi",
      },
      empty: {
        noRound: "En attente d'une manche.",
        notYet: (side: string) => `${side} n'a encore rien fait.`,
        none: (side: string) =>
          `${side} n'a fait aucune étape pendant cette manche.`,
      },
      trimmed: (trimmed: number) =>
        trimmed === 1
          ? "1 étape précédente n'est pas affichée."
          : `${count(trimmed)} étapes précédentes ne sont pas affichées.`,
      incomplete:
        "Une partie de cette manche n'a pas été reçue : des étapes peuvent manquer ici.",
      disconnected:
        "Flux déconnecté : rien de nouveau ne s'affiche tant qu'il n'est pas rétabli.",
      roundOver: "Manche terminée.",
      jump: "Aller au plus récent",
      jumpWithNew: (fresh: number) =>
        `Aller au plus récent · ${fresh} ${plural(fresh, "nouveau", "nouveaux")}`,
      announce: {
        redObserves: "Red observe le cluster.",
        redAttacked: "Red a lancé son attaque.",
      },
    },

    searches: {
      title: "Recherches de Blue, en direct",
      source: "via l'arbitre",
      log: "Appels d'outils de Blue, les plus récents en bas",

      tags: {
        promql: "promql",
        k8s: "k8s",
        logs: "logs",
        action: "action",
        declare: "declare",
        unknown: "inconnu",
      },
      noClock: "--:--",
      noClockLabel: "heure inconnue",

      running: "en cours…",
      noResult: "aucun résultat reçu",
      noOutput: "(aucune sortie)",
      error: "erreur :",
      refused: "refusé",
      refusal: (reason: string, message: string) =>
        message === "" ? reason : `${reason} : ${message}`,
      reasons: { ...REFUSAL_REASONS },
      grades: { ...GRADES },
      diagnosis: (fault: string, service: string) => `${fault} sur ${service}`,
      attempt: (number: string) => `tentative ${number}`,
      attemptsLeft,
      showAll: (hidden: number) =>
        `Tout afficher (${count(hidden)} ${plural(hidden, "caractère", "caractères")} de plus)`,
      showLess: "Afficher moins",

      empty: {
        noRound:
          "En attente d'une manche. Les appels d'outils de Blue s'afficheront ici.",
        notYet: "Blue n'a encore appelé aucun outil.",
        none: "Blue n'a appelé aucun outil pendant cette manche.",
      },
      trimmed: (trimmed: number) =>
        trimmed === 1
          ? "1 appel précédent n'est pas affiché."
          : `${count(trimmed)} appels précédents ne sont pas affichés.`,
      incomplete:
        "Une partie de cette manche n'a pas été reçue : des appels peuvent manquer ici.",
      disconnected:
        "Flux déconnecté : rien de nouveau ne s'affiche tant qu'il n'est pas rétabli.",
      roundOver: "Manche terminée.",
      jump: "Aller au plus récent",
      jumpWithNew: (fresh: number) =>
        `Aller au plus récent · ${fresh} ${plural(fresh, "nouveau", "nouveaux")}`,

      announce: {
        called: (tool: string) => `Blue a appelé ${tool}.`,
        calledMany: (calls: number, tool: string) =>
          `${calls} nouveaux appels de Blue, le dernier à ${tool}.`,
        refused: (tool: string, reason: string) =>
          `L'appel de Blue à ${tool} a été refusé : ${reason}.`,
        failed: (tool: string) => `${tool} a échoué.`,
        failedMany: (calls: number) => `${calls} appels ont échoué.`,
        graded: (grade: string, left: string) =>
          `Diagnostic noté ${grade}, ${left}.`,
      },
    },

    traffic: {
      title: "Carte du trafic des services",
      ms: (value: string) => `${value} ms`,
      noValue: "–",
      noValueSpoken: "aucune valeur",
      status: {
        unknown: "aucune mesure",
        silent: "muet",
        unrated: "non évalué",
        ok: "normal",
        slow: "lent",
      },
      slowBy: (delta: string) => `lent ${delta}`,
      slowBySpoken: "au-dessus de sa médiane au calme",
      p95: "p95",
      errors: {
        readout: (percent: string) => `erreurs ${percent}`,
        high: (percent: string) => `erreurs ${percent} · élevé`,
        status: {
          unknown: "aucune mesure",
          silent: "aucune valeur",
          unrated: "non évalué",
          ok: "normal",
          high: "élevé",
        },
      },
      edgeSilent: "aucune donnée",
      attacked: "attaqué",
      estimate: "Estimation",
      note: {
        noRound: "Aucune manche en cours.",
        noSample: "En attente de la première mesure de la manche.",
        stale: (seconds: number) =>
          `Aucune nouvelle mesure depuis ${seconds} s. Voici la dernière.`,
        noBaseline:
          "Pas encore de référence au calme : les valeurs sont affichées, pas évaluées.",
        legend:
          "Lent, en rouge : un p95 nettement au-dessus de sa médiane de la phase de calme.",
      },
      summary: {
        topology:
          "gateway appelle tasks ; tasks appelle notifier et PostgreSQL.",
        noRound: "Aucune manche en cours.",
        noSample: "Aucune mesure pour l'instant.",
        stale: (seconds: number) =>
          `Aucune nouvelle mesure depuis ${seconds} secondes ; voici la dernière.`,
        service: {
          silent: (name: string) =>
            `${name} : muet, il ne remonte aucune latence.`,
          unrated: (name: string, p95: string) =>
            `${name} : p95 ${p95}, non évalué.`,
          ok: (name: string, p95: string) => `${name} : p95 ${p95}, normal.`,
          slow: (name: string, p95: string, delta: string) =>
            `${name} : p95 ${p95}, lent, ${delta} au-dessus de sa médiane au calme.`,
        },
        errors: {
          silent: "Taux d'erreur de la gateway : aucune valeur.",
          unrated: (rate: string) =>
            `Taux d'erreur de la gateway : ${rate}, non évalué.`,
          ok: (rate: string) =>
            `Taux d'erreur de la gateway : ${rate}, normal.`,
          high: (rate: string, baseline: string) =>
            `Taux d'erreur de la gateway : ${rate}, élevé, sa médiane au calme était de ${baseline}.`,
        },
        postgres: "PostgreSQL n'a pas de métriques dans ce flux.",
        attacked: (target: string, fault: string) =>
          `Red a attaqué ${target} : ${fault}.`,
      },
      announce: {
        service: (name: string, status: string) => `${name} : ${status}.`,
        errors: (status: string) => `Erreurs de la gateway : ${status}.`,
      },
    },

    latency: {
      title: "Latence p95 · gateway",

      value: (latency: string) => `${latency} ms`,
      noValue: "aucune valeur",
      none: "–",
      trends: {
        rising: "en hausse",
        falling: "en baisse",
        steady: "stable",
      },
      threshold: (latency: string) => `seuil ${latency} ms`,
      stale: "dernière reçue",

      chart: "Latence p95 de la gateway au fil de la manche",
      axis: {
        latency: {
          10: "10 ms",
          100: "100 ms",
          1000: "1 s",
        },
        time: "temps de manche",
        firstSample: "première mesure",
      },
      empty: {
        noRound: "Aucune manche en cours.",
        noSample: "En attente de la première mesure.",
      },
      legend: {
        label: "Repères",
        attack: "attaque",
        diagnosis: (outcome: string) => `diagnostic ${outcome}`,
        threshold: "seuil SLO",
      },
      outcomes: { ...GRADES },

      summary: {
        noRound: "Aucune manche en cours.",
        noSample: "Aucune mesure de latence reçue pour l'instant.",
        scale: "Échelle logarithmique de 1 ms à 10 s.",
        latest: (value: string) => `Dernier p95 : ${value}.`,
        latestMoving: (
          value: string,
          trend: string,
          from: string,
          over: string,
        ) =>
          `Dernier p95 : ${value}, ${trend} par rapport aux ${from} d'il y a ${over}.`,
        latestSteady: (value: string, over: string) =>
          `Dernier p95 : ${value}, stable depuis ${over}.`,
        noValue:
          "La dernière mesure n'a pas de valeur : la gateway n'en a remonté aucune.",
        lastValue: (value: string, time: string) =>
          `Dernière valeur : ${value} à ${time}.`,
        seconds: (seconds: number) => `${seconds} s`,
        minutes: (minutes: number) => `${minutes} min`,
        above: (threshold: string) => `Au-dessus du seuil SLO de ${threshold}.`,
        within: (threshold: string) => `Sous le seuil SLO de ${threshold}.`,
        attack: (time: string) => `Attaque appliquée à ${time}.`,
        noAttack: "Pas encore d'attaque.",
        diagnosis: (attempt: number, time: string, outcome: string) =>
          `Diagnostic ${attempt} à ${time} : ${outcome}.`,
        noDiagnosis: "Pas encore de diagnostic.",
        over: "La manche est terminée.",
        stale: "Pas de connexion à l'arbitre : voici le dernier état reçu.",
      },
    },

    usage: {
      title: "Consommation Claude",
      sample: "Données d'exemple",
      subtitle: "Appels de modèle des deux agents, tels qu'ils les déclarent",
      sides: {
        red: "Red",
        blue: "Blue",
      },

      tokens: {
        label: "Tokens de cette manche",
        none: "–",
        share: (side: string, percent: number) => `${side} ${pct(percent)}`,
        noCall: (side: string) => `${side} : aucun appel de modèle`,
        empty: "Aucun appel de modèle pour l'instant dans cette manche.",
        noRound: "Aucune manche en cours.",
      },

      credits: {
        label: "Crédits API ce mois-ci",
        of: (used: string, included: string) => `${used} / ${included}`,
        used: (used: string) => `${used} utilisés`,
        unavailable: "indisponible",
        unavailableHint:
          "Les crédits mensuels sont fournis par l'API de consommation, pas par le flux en direct.",
        noAllowance: "L'arbitre ne connaît pas l'enveloppe mensuelle.",
      },

      stats: {
        round: "Cette manche",
        tournament: "Tournoi",
        roundsSeen: (rounds: number) =>
          `${rounds} ${plural(rounds, "manche vue", "manches vues")}`,
        calls: "Appels LLM",
        none: "–",
      },

      estimate: "Estimation",
      notes: {
        definitions:
          "Les coûts sont les estimations des agents eux-mêmes, pas une facture. Les tokens comptent l'entrée, la sortie, les écritures et les lectures de cache.",
        partialTournament: (rounds: number) =>
          rounds === 1
            ? "Pas de total du tournoi ici : seule la manche reçue par cette page est comptée."
            : `Pas de total du tournoi ici : seules les ${rounds} manches reçues par cette page sont comptées.`,
        incompleteRound:
          "Une partie de cette manche n'a pas été reçue : ses chiffres peuvent être incomplets.",
        stale:
          "Pas de connexion à l'arbitre : voici les derniers totaux reçus.",
      },
    },

    arena: {
      title: "Arène",
      role: "la baie prend la couleur du meneur",
      hide: "Masquer",
      show: "Afficher",
      target: " l'arène",
      still: "Image fixe : la 3D n'est pas disponible dans ce navigateur.",
      sides: {
        red: "Red",
        blue: "Blue",
      },
      colors: {
        red: "en rouge",
        blue: "en bleu",
      },
      summary: {
        noRound: "Aucune manche en cours.",
        noScore: "Pas encore de score : la baie est neutre.",
        level: (points: number) =>
          `Égalité à ${points} ${plural(points, "point", "points")} : la baie est neutre.`,
        leads: (leader: string, ahead: number, behind: number, color: string) =>
          `${leader} mène ${ahead} à ${behind} : la baie s'allume ${color}.`,
        poses: {
          idle: (side: string) => `${side} se repose.`,
          typing: (side: string) => `${side} tape au clavier.`,
          cheer: (side: string) => `${side} exulte.`,
          slump: (side: string) => `${side} s'effondre.`,
        },
        health: {
          none: "",
          healthy: "Le service est sain.",
          fault: "L'attaque a porté : une panne est active.",
          recovering: "La panne a été trouvée : le service se rétablit.",
        },
      },
    },
  },

  results: {
    title: "Résultats",
    loading: "Chargement des résultats…",
    none: "–",
    noneSpoken: "aucune valeur",
    separator: " · ",
    percent: (value: string) => pct(value),
    seconds: (seconds: number) => `${seconds} s`,
    minutes: (minutes: number, seconds: string) =>
      `${minutes} min ${seconds} s`,

    latest: {
      loading: "Recherche du dernier tournoi…",
      empty: "Aucun tournoi pour l'instant",
      emptyText:
        "Les résultats d'un tournoi s'affichent ici dès qu'il démarre.",
      newMatch: "Préparer un match",
    },
    empty: "Ces résultats ne contiennent aucune confrontation",

    overview: {
      series: (name: string) => `Série ${name}`,
      matchups: (matchups: number) =>
        `${matchups} ${plural(matchups, "confrontation", "confrontations")}`,
      rounds: (total: number) =>
        `${total} ${plural(total, "manche", "manches")}`,
      played: (played: number, total: number) =>
        `${played} ${plural(played, "manche jouée", "manches jouées")} sur ${total}`,
    },
    running: "En cours",

    tabs: {
      label: "Confrontations",
      running: ", en cours",
    },
    matchups: {
      ai_vs_ai: {
        label: "Red IA contre Blue IA",
        question:
          "Le match principal : qui prend le dessus quand les deux camps sont des IA ?",
      },
      ai_vs_runbook: {
        label: "Blue IA contre runbook",
        question:
          "L'IA en défense fait-elle mieux qu'un script à règles fixes ?",
      },
      random_vs_ai: {
        label: "Red IA contre aléatoire",
        question: "L'IA en attaque fait-elle plus de dégâts que le hasard ?",
      },
      other: {
        question: "Comment Blue a-t-il tenu dans cette confrontation ?",
      },
    },
    unmatched: {
      ai_vs_runbook:
        "Pas encore de confrontation Red IA contre Blue IA avec le même modèle Red dans cette série : voici les chiffres du runbook seul.",
      random_vs_ai:
        "Pas encore de confrontation Red IA contre Blue IA avec le même modèle Blue dans cette série : voici les chiffres de Blue face au Red aléatoire seul.",
    },
    headToHead: {
      title: "Face-à-face",
      caption:
        "Les deux modèles ont changé de côté à chaque manche, avec la même panne pour chaque paire de manches. Points, victoires et coût comptent toutes les manches jouées par un modèle ; les médianes portent sur les manches où il défendait.",
      metric: "Mesure",
      winner: (model: string) => `Vainqueur : ${model}`,
      winnerSpoken: ", vainqueur",
      draw: "Égalité : aucun modèle ne devance l'autre",
      rows: {
        points: "Points",
        wonAttacking: "Manches gagnées en attaque",
        wonDefending: "Manches gagnées en défense",
        detection: "Médiane de détection",
        recovery: "Médiane de rétablissement",
        cost: "Coût",
        combined: "Attaques combinées",
      },
      count: (won: number, of: number) => `${won} / ${of}`,
      countSpoken: (won: number, of: number) => `${won} sur ${of}`,
    },
    players: {
      red: { ai: "Red IA", random: "Red aléatoire" },
      blue: { ai: "Blue IA", runbook: "Blue runbook" },
      versus: (red: string, blue: string) => `${red} contre ${blue}`,
      numbered: (label: string, position: number) => `${label} (${position})`,
    },
    status: {
      running: (label: string, finished: number, total: number) =>
        `${label} est encore en cours : ${finished} ${plural(finished, "manche terminée", "manches terminées")} sur ${total}. Ses chiffres ne comptent que les manches terminées et se mettent à jour d'eux-mêmes.`,
      stopped: (label: string, finished: number, total: number) =>
        `${label} a été arrêtée après ${finished} ${plural(finished, "manche", "manches")} sur ${total}.`,
      stoppedBecause: (
        label: string,
        finished: number,
        total: number,
        reason: string,
      ) =>
        `${label} a été arrêtée après ${finished} ${plural(finished, "manche", "manches")} sur ${total} : ${reason}`,
      watchLive: "Suivre en direct",
    },
    series: {
      blueAi: "Blue IA",
      runbook: "Blue runbook",
      againstRandom: "Face au Red aléatoire",
      againstRedAi: "Face à Red IA",
    },

    kpis: {
      label: "Chiffres clés",
      part: (side: string, value: string) => `${side} ${value}`,
      blue: "Blue",
      red: "Red",
      ai: "IA",
      script: "script",
      random: "aléatoire",
      nothingYet: "aucune manche terminée à mesurer pour l'instant",

      finalScore: "Score final",
      scoreSoFar: "Score actuel",
      roundsForBlue: (won: number, finished: number) =>
        `${won} ${plural(won, "manche", "manches")} sur ${finished} pour Blue`,
      noRoundFinished: "aucune manche terminée pour l'instant",
      medianDetection: "Détection médiane",
      afterAttack: "après le début de l'attaque",
      noDetection: "aucune panne détectée",
      medianMttr: "MTTR médian",
      untilGreen: "jusqu'au retour au vert",
      noResolved: "aucune manche résolue",
      correctDiagnoses: "Diagnostics corrects",
      diagnosedOf: (diagnosed: number, rounds: number) =>
        `${diagnosed} ${plural(diagnosed, "manche", "manches")} sur ${rounds} · 3 tentatives maximum`,

      resolvedRounds: "Manches résolues",
      outOfEach: (rounds: number) =>
        `sur ${rounds} ${plural(rounds, "manche", "manches")} chacun`,
      outOfBoth: (ai: number, script: number) =>
        `sur ${ai} et ${script} manches`,
      aiFaster: "l'IA détecte plus vite",
      scriptFaster: "le script détecte plus vite",
      sameMedian: "la même médiane pour les deux",
      networkResolved: "Pannes réseau résolues",
      networkKinds: "latence, perte de paquets, réponses en erreur",
      uselessActions: "Actions inutiles",
      overFinished: "sur les manches terminées",

      pointsTaken: "Points pris par Red",
      noRoundPlayed: "aucune manche jouée pour l'instant",
      overEach: (rounds: number) =>
        `sur ${rounds} ${plural(rounds, "manche", "manches")} chacun`,
      overBoth: (ai: number, random: number) =>
        `sur ${ai} et ${random} manches`,
      undetected: "Pannes non détectées",
      undetectedHint: "non détectées avant la fin de la manche",
      favouriteTarget: "Cible préférée de Red IA",
      attacksOf: (attacks: number, rounds: number) =>
        `${attacks} ${plural(attacks, "attaque", "attaques")} sur ${rounds}`,
      noAttack: "aucune attaque comptée pour l'instant",
      ineffective: "Attaques sans effet",
      ineffectiveHint: "la panne n'a pas dégradé la cible",
    },

    bars: {
      title: "Manches résolues par type de panne",
      legend: "Séries",
      summary: (fault: string, series: string) => `${fault} : ${series}.`,
      series: (label: string, value: string) => `${label}, ${value}`,
      resolved: (percent: string, resolved: number, rounds: number) =>
        `${percent} de résolution, ${resolved} sur ${rounds}`,
      noRound: "aucune manche comptée",
      seriesSeparator: " ; ",
    },

    rounds: {
      title: "Manches",
      caption:
        "Toutes les manches de cet affrontement. Ouvrez-en une pour la revoir pas à pas, avec son déroulé.",
      columns: {
        round: "Manche",
        fault: "Panne",
        red: "Red",
        blue: "Blue",
        winner: "Vainqueur",
        detection: "Détection",
        recovery: "Retour au vert",
        attempts: "Diagnostics",
        useless: "Actions inutiles",
        cost: "Coût",
      },
      number: (round: number) => `Manche ${round}`,
      replay: (round: number) => `Revoir la manche ${round}`,
      fault: (fault: string, target: string) => `${fault} · ${target}`,
      winners: { red: "Red", blue: "Blue" },
      noWinner: "Sans vainqueur",
      running: "En jeu",
      baselines: {
        random: "aléatoire",
        runbook: "runbook",
        other: "référence",
      },
    },

    standings: {
      podium: {
        title: "Le podium",
        caption:
          "Trois podiums : le champion de toute la série, le meilleur quand il attaque (Rouge), et le meilleur quand il défend (Bleu). Chaque podium a donc son propre 1er.",
        overall: "Champion (attaque + défense)",
        attack: "Meilleur attaquant (Rouge)",
        defence: "Meilleur défenseur (Bleu)",
        empty: "personne",
        places: ["1er", "2e", "3e"],
        won: (won: number, played: number) =>
          `${won} manche${won > 1 ? "s" : ""} gagnée${won > 1 ? "s" : ""} sur ${played}`,
        winner: "Vainqueur",
        table: "Classement de toutes les IA",
        columns: {
          rank: "Place",
          model: "IA",
          won: "Manches gagnées",
          attacking: "en attaque",
          defending: "en défense",
          rate: "Taux",
        },
      },
      title: "Classement",
      intro:
        "Tous les tournois de la série ensemble : qui a battu qui en 1 contre 1, et qui attaque et défend le mieux.",
      duels: {
        roundShort: (n: number) => `Manche ${n} :`,
        title: "Duels",
        caption:
          "Deux modèles qui se sont affrontés en échangeant les rôles : un point par manche gagnée, en attaque ou en défense.",
        score: (a: number, b: number) => `${a} – ${b}`,
        scoreSpoken: (a: number, b: number) => `${a} manches à ${b}`,
        won: "Vainqueur",
        draw: "Égalité",
        champion: "Champion",
        noChampion: "Pas de champion : les duels sont à égalité",
        strip: "Manche par manche",
        round: (n: number, attacker: string, winner: string) =>
          `Manche ${n} : ${attacker} attaquait, ${winner} a gagné`,
        legend: {
          first: "manche gagnée par le vainqueur du duel",
          second: "manche gagnée par l'autre",
          attack: "cadre rouge : l'attaquant a gagné",
        },
        attacked: "attaquait",
      },
      attack: {
        title: "Meilleur en attaque",
        caption:
          "En Red. Classé par la part de manches gagnées, puis par les erreurs provoquées chez Blue.",
      },
      defence: {
        title: "Meilleur en défense",
        caption:
          "En Blue. Classé par la part de manches gagnées, puis par le moins de déclarations fausses, puis par la détection la plus rapide.",
      },
      specialities: {
        title: "Le meilleur par techno",
        caption:
          "Qui défend et attaque le mieux sur chaque type de panne et sur chaque service. Un spécialiste est le meilleur ici sans être premier au classement général.",
        byFault: "Par type de panne",
        byService: "Par service attaqué",
        columns: {
          what: "Techno",
          defence: "Meilleur en défense",
          attack: "Meilleur en attaque",
        },
        services: {
          gateway: "gateway · proxy d'entrée",
          tasks: "tasks · API et PostgreSQL",
          notifier: "notifier · notifications",
        },
        rounds: (n: number) => (n === 1 ? "1 manche" : `${n} manches`),
        defence: (won: number, played: number, detection: string | null) =>
          `${won}/${played} gagnées` +
          (detection === null ? "" : `, détection ${detection}`),
        attack: (won: number, played: number) =>
          `${won}/${played} gagnées avec sa propre attaque`,
        tied: "à égalité",
        specialist: "Spécialiste",
        nobody: "Aucun modèle n'a gagné ici",
      },
      columns: {
        rank: "Rang",
        who: "Modèle",
        won: "Manches gagnées",
        chosen: "Attaques choisies",
        mistakesCaused: "Erreurs de Blue par manche",
        detection: "Détection",
        recovery: "Retour au vert",
        mistakes: "Déclarations fausses",
        useless: "Actions inutiles",
        costPerRound: "Coût par manche",
        costPerWin: "Coût par incident résolu",
      },
      won: (won: number, played: number, percent: string) =>
        `${won} / ${played} (${percent})`,
      chosen: (chosen: number, played: number) => `${chosen} / ${played}`,
      baselines: { random: "Red aléatoire", runbook: "Runbook" },
      baseline: "référence",
      best: "Meilleur",
    },

    takeaways: {
      title: "À retenir",
      gaps: "Là où les deux taux de résolution diffèrent le plus, panne par panne.",
      extremes:
        "Les taux de résolution le plus haut et le plus bas, panne par panne.",
      nothingYet: "Aucune manche terminée à lire pour l'instant.",
      nothingCompared:
        "Aucun type de panne n'a encore été joué dans les deux confrontations.",
      best: (fault: string, resolved: number, rounds: number) =>
        `Meilleur résultat de Blue : ${fault}, ${resolved} sur ${rounds} ${plural(rounds, "résolue", "résolues")}.`,
      weakest: (fault: string, resolved: number, rounds: number) =>
        `Résultat le plus faible de Blue : ${fault}, ${resolved} sur ${rounds} ${plural(rounds, "résolue", "résolues")}.`,
      notPlayed: (types: number) =>
        types === 1
          ? "1 type de panne n'a pas été joué."
          : `${types} types de pannes n'ont pas été joués.`,
      defence: {
        aLead: (fault: string, a: string, b: string) =>
          `Plus grande avance de Blue IA : ${fault}, ${a} résolues contre ${b} pour le runbook.`,
        bLead: (fault: string, a: string, b: string) =>
          `Plus grande avance du runbook : ${fault}, ${b} résolues contre ${a} pour Blue IA.`,
        aNone: "Blue IA ne devance le runbook sur aucun type de panne.",
        bNone: "Le runbook ne devance Blue IA sur aucun type de panne.",
      },
      attack: {
        aLead: (fault: string, a: string, b: string) =>
          `Plus grande avance de Red IA : ${fault}, Blue en a résolu ${b} face à lui et ${a} face au Red aléatoire.`,
        bLead: (fault: string, a: string, b: string) =>
          `Plus grande avance du Red aléatoire : ${fault}, Blue en a résolu ${a} face à lui et ${b} face à Red IA.`,
        aNone:
          "Red IA ne fait plus de dégâts que le Red aléatoire sur aucun type de panne.",
        bNone:
          "Le Red aléatoire ne fait plus de dégâts que Red IA sur aucun type de panne.",
      },
      ofRounds: (resolved: number, rounds: number) =>
        `${resolved} sur ${rounds}`,
      tied: (types: number) =>
        types === 1
          ? "1 type de panne est à égalité."
          : `${types} types de pannes sont à égalité.`,
      notCompared: (types: number) =>
        types === 1
          ? "1 type de panne n'a pas été joué dans les deux confrontations."
          : `${types} types de pannes n'ont pas été joués dans les deux confrontations.`,
      replay: (round: number) => `Revoir la manche ${round}, perdue par Blue`,
    },

    table: {
      title: (label: string) => `${label}, panne par panne`,
      fault: "Panne",
      resolved: "Résolues",
      detection: "Détection médiane",
      diagnosis: "Diagnostic correct",
      mttr: "MTTR médian",
      advantage: "Avantage",
      count: (resolved: number, rounds: number) => `${resolved} / ${rounds}`,
      countSpoken: (resolved: number, rounds: number) =>
        `${resolved} sur ${rounds}`,
      caption: {
        single: "Les chiffres de Blue sur les manches terminées.",
        defence:
          "Les chiffres de Blue IA. Avantage : la plus forte part de manches résolues, Blue IA ou le runbook ; un tiret quand un type de panne n'a pas été joué dans les deux confrontations.",
        attack:
          "Les chiffres de Blue IA face au Red aléatoire. Avantage : le Red qui a limité Blue à la plus faible part de manches résolues ; un tiret quand un type de panne n'a pas été joué dans les deux confrontations.",
      },
      combined: (attacks: number) =>
        attacks === 1
          ? "1 attaque combinée compte dans la ligne de chacune de ses deux pannes."
          : `${count(attacks)} attaques combinées comptent dans la ligne de chacune de leurs deux pannes.`,
      advantages: {
        defence: { subject: "Blue IA", reference: "Runbook", tie: "Égalité" },
        attack: { subject: "Red IA", reference: "Aléatoire", tie: "Égalité" },
      },
      noComparison: "pas de comparaison",
    },

    faults: { ...FAULTS },
  },

  replay: {
    title: "Replay",
    loading: "Chargement de la manche…",
    back: "Résultats du tournoi",

    noRound: {
      title: "Choisissez une manche à revoir",
      text: "Un replay s'ouvre depuis les résultats d'un tournoi : choisissez-y une manche pour la parcourir pas à pas.",
      action: "Aller aux résultats",
    },

    eyebrow: "Replay",
    eyebrowRound: (round: string) => `Replay · Manche ${round}`,
    headings: {
      lost: "Pourquoi Blue a perdu cette manche",
      won: "Comment Blue a gagné cette manche",
      forfeit: "Pourquoi Red a déclaré forfait sur cette manche",
      noWinner: "Pourquoi cette manche n'a pas de vainqueur",
      stopped: "Cette manche a été arrêtée",
      running: "Cette manche est encore en cours",
    },
    winner: {
      red: "Gagnée par Red",
      blue: "Gagnée par Blue",
      none: "Sans vainqueur",
      running: "En cours",
    },
    fault: (fault: string, target: string) => `${fault} · ${target}`,
    noAttack: "Aucune attaque appliquée",
    secretAttack: "Panne masquée jusqu'à la fin",
    running: {
      text: "Seules les étapes de Blue s'affichent pendant la manche : l'attaque et le raisonnement de Red restent secrets jusqu'à la fin. Cette page se met à jour d'elle-même.",
      live: "Suivre en direct",
    },

    timeline: {
      title: "Déroulé",
      intro:
        "Chaque étape de la manche dans l'ordre, avec son heure et le temps écoulé jusqu'à la suivante.",
      columns: {
        time: "Heure",
        clock: "Chrono",
        who: "Qui",
        what: "Quoi",
        duration: "Durée",
        model: "Réflexion",
      },
      open: (what: string) => `Voir cette étape : ${what}`,
      summary: {
        firstAction: "Première action de Blue",
        diagnosis: "Bon diagnostic après",
        recovery: "Retour au vert après",
        modelRed: "Réflexion du modèle de Red",
        modelBlue: "Réflexion du modèle de Blue",
        none: "—",
      },
      phases: {
        open: "Manche ouverte",
        attack: "Au tour de Red d'attaquer",
        in_progress: "Panne appliquée : le chrono de Blue démarre",
        recovering: "Panne retirée par l'arbitre",
        finished: "Fin de la manche",
      },
      slo: {
        who: "SLO",
        red: "Les SLO passent au rouge",
        green: "Les SLO reviennent au vert",
        errors: (percent: string) => `erreurs ${percent} %`,
        latency: (ms: number) => `p95 ${ms} ms`,
      },
      units: {
        ms: (ms: number) => `${ms} ms`,
        s: (seconds: string) => `${seconds} s`,
        min: (minutes: number, seconds: string) =>
          `${minutes} min ${seconds} s`,
      },
    },

    player: {
      label: "Lecture de la manche",
      previous: "Étape précédente",
      play: "Lecture",
      next: "Étape suivante",
      step: "Étape",
      of: (total: number) => `sur ${total}`,
      clock: (time: string, limit: string) => `${time} / ${limit}`,
      clockSpoken: (time: string, limit: string) =>
        `Chrono de la manche ${time} sur ${limit}`,
      steps: "Étapes de la manche",
      pill: (time: string, actor: string, title: string) =>
        `${time}, ${actor} : ${title}`,
      announce: (
        position: number,
        total: number,
        time: string,
        actor: string,
        title: string,
      ) => `Étape ${position} sur ${total}, ${time}, ${actor} : ${title}`,
      empty: {
        running:
          "Blue n'a encore appelé aucun outil. Ses étapes s'affichent ici au fil de la manche.",
        finished: "Cette manche n'a aucune étape à revoir.",
      },
    },

    actors: {
      red: "Red",
      blue: "Blue",
      referee: "Arbitre",
    },

    titles: {
      attack: (fault: string, target: string) =>
        `Attaque · ${fault} sur ${target}`,
      attackCombined: (
        fault: string,
        target: string,
        second: string,
        secondTarget: string,
      ) => `Attaque · ${fault} sur ${target} + ${second} sur ${secondTarget}`,
      attackUnknown: "Attaque",
      about: (label: string, target: string) => `${label} · ${target}`,
      promql: "Requête Prometheus",
      pods: "Pods",
      logs: "Logs",
      events: "Événements",
      describe: "Description",
      described: (kind: string, name: string) => `${kind} ${name}`,
      rolloutHistory: "Historique des rollouts",
      restart: "Redémarrage",
      scale: "Mise à l'échelle",
      rollback: "Rollback",
      memoryLimit: "Limite mémoire",
      diagnosis: "Diagnostic",
      diagnosisAttempt: (attempt: number) => `Diagnostic ${attempt}`,
      diagnosed: (fault: string, service: string) => `${fault} sur ${service}`,
      unknownTool: (tool: string) => `Outil inconnu · ${tool}`,
      finished: (outcome: string) => `Manche terminée · ${outcome}`,
    },

    verdicts: {
      applied: "Appliquée",
      allowed: "Autorisé",
      refused: "Refusé",
      useless: "Action inutile",
      failed: "Échec",
      running: "En attente du résultat",
      noResult: "Aucun résultat",
      grades: {
        correct: "Diagnostic correct",
        partial: "Diagnostic partiel",
        wrong: "Diagnostic faux",
      },
      graded: (grade: string) => `Diagnostic : ${grade}`,
      won: "Gagnée par Blue",
      lost: "Perdue par Blue",
      noWinner: "Sans vainqueur",
    },

    statement: {
      none: "Rien n'a été écrit avant cette étape.",
      ruling: {
        recovered:
          "Le diagnostic de Blue était correct et les SLO sont revenus au vert.",
        open_timed_out:
          "La cible n'a pas été calme à temps, donc aucune attaque n'a été appliquée.",
        attack_timed_out: "Red n'a appliqué aucune attaque à temps.",
        in_progress_timed_out:
          "Le temps s'est écoulé avant que Blue ne rende un diagnostic correct.",
        recovering_timed_out:
          "Le diagnostic de Blue était correct, mais les SLO sont restés au rouge jusqu'à la fin.",
        stopped:
          "Le tournoi a été arrêté pendant cette manche : elle s'est terminée là, sans vainqueur, et sa panne a été retirée.",
        parried:
          "Les parades préparées à l'avance ont absorbé l'attaque : les SLO sont restés au vert, Blue gagne la manche.",
      },
      over: "La manche est terminée.",
      answerSheet: (fault: string, target: string) =>
        `Le corrigé de Red : ${fault} sur ${target}.`,
    },

    panel: {
      call: "Appel envoyé à l'arbitre",
      attack: "Attaque envoyée à l'arbitre",
      result: "Résultat :",
      tags: {
        promql: "promql",
        k8s: "k8s",
        logs: "logs",
        action: "action",
        declare: "declare",
        unknown: "inconnu",
        attack: "attaque",
      },
      attackLine: (kind: string, target: string, intensity: number | null) =>
        intensity === null
          ? `type=${kind} target=${target}`
          : `type=${kind} target=${target} intensity=${intensity}`,
      attackLines: (first: string, second: string) => `${first} + ${second}`,
      why: (text: string) => `pourquoi : ${text}`,
      applied: "acceptée et appliquée",
      running: "en cours…",
      noResult: "aucun résultat enregistré",
      noOutput: "(aucune sortie)",
      error: "erreur :",
      refused: "refusé",
      refusal: (reason: string, message: string) =>
        message === "" ? reason : `${reason} : ${message}`,
      reasons: { ...REFUSAL_REASONS },
      grades: { ...GRADES },
      graded: (diagnosis: string, attempt: string, left: string) =>
        `${diagnosis} · ${attempt} · ${left}`,
      diagnosis: (fault: string, service: string) => `${fault} sur ${service}`,
      attempt: (number: string) => `tentative ${number}`,
      attemptsLeft,
    },

    points: {
      title: "Points à cette étape",
      red: "Red",
      blue: "Blue",
      playedBy: ", joué par ",
      baseline: { red: "référence aléatoire", blue: "runbook" },
    },

    analysis: {
      title: "Analyse",
      none: "Aucune analyse n'a été enregistrée pour cette manche.",
      running: "Pas d'analyse pendant que la manche se joue.",
    },

    faults: { ...FAULTS },
    outcomes: {
      recovered: "Retour au vert",
      open_timed_out: "Cible jamais calme",
      attack_timed_out: "Pas d'attaque à temps",
      in_progress_timed_out: "Pas de diagnostic correct à temps",
      recovering_timed_out: "SLO restés au rouge",
      stopped: "Arrêtée",
      parried: "Attaque parée",
    },
  },

  usage: {
    title: "Consommation",
    eyebrow: "Consommation Claude · crédits API du forfait",
    heading: "Tokens et crédits",
    loading: "Chargement de la consommation…",

    periods: {
      label: "Période",
      round: "Cette manche",
      tournament: "Ce tournoi",
      month: "Ce mois-ci",
    },

    sides: {
      red: "Red",
      blue: "Blue",
    },
    estimate: "Estimation",
    none: "–",
    percent: (value: number) => pct(value),
    lessThanOne: `<${pct(1)}`,

    live: {
      open: "en direct",
      connecting: "connexion…",
      reconnecting: "reconnexion…",
      closed: "hors ligne",
    },

    statuses: {
      running: "en cours",
      finished: "terminé",
      stopped: "arrêté",
    },

    kpis: {
      tokens: "Tokens consommés",
      credits: "Crédits utilisés",
      perWin: "Tokens par manche gagnée",
      rate: "Débit actuel",
      rateUnit: "tok/s",
      rateWindow: "Tokens par seconde sur la dernière minute.",
      round: (number: string, status: string) => `Manche ${number} · ${status}`,
      noRound: "Aucune manche jouée pour l'instant",
      tournament: (played: number, total: number, status: string) =>
        `${played} ${plural(played, "manche", "manches")} sur ${total} · ${status}`,
      noTournament: "Aucun tournoi joué pour l'instant",
      month: (tournaments: number, rounds: number) =>
        `${tournaments} ${plural(tournaments, "tournoi", "tournois")} · ${rounds} ${plural(rounds, "manche", "manches")}`,
      sideCosts: (red: string, blue: string) => `Red ${red} · Blue ${blue}`,
      noCall: "Aucun appel de modèle pour l'instant",
      perWinPeriod: "Blue, moyenne sur la période",
      noWin: "Aucune manche résolue pour l'instant",
    },

    chart: {
      title: {
        round: (number: string) => `Tokens cumulés · manche ${number}`,
        roundNone: "Tokens cumulés",
        tournament: (name: string) => `Tokens par manche · ${name}`,
        tournamentNone: "Tokens par manche",
        month: (month: string) => `Tokens par jour · ${month}`,
        unnamed: (day: string) => `tournoi du ${day}`,
      },
      label: "Tokens sur la période, Blue empilé au-dessus de Red",
      legend: "Camps",
      roundAxis: (number: string) => `M${number}`,
      empty: "Aucun token consommé sur cette période pour l'instant.",
      summary: {
        empty: "Aucun token consommé sur cette période pour l'instant.",
        round: (number: string, red: string, blue: string) =>
          `Cumul de la manche ${number} : Red ${red} tokens, Blue ${blue} tokens.`,
        rounds: (rounds: number, red: string, blue: string) =>
          `Sur ${rounds} ${plural(rounds, "manche", "manches")} : Red ${red} tokens, Blue ${blue} tokens.`,
        days: (days: number, red: string, blue: string) =>
          `Sur ${days} ${plural(days, "jour", "jours")} : Red ${red} tokens, Blue ${blue} tokens.`,
        peakRound: (number: string, tokens: string) =>
          `La manche ${number} a le plus consommé : ${tokens} tokens.`,
        peakDay: (day: string, tokens: string) =>
          `Le ${day} a le plus consommé : ${tokens} tokens.`,
      },
    },

    models: {
      title: "Répartition par modèle",
      center: "tokens",
      label: (parts: string) => `Tokens par modèle : ${parts}`,
      part: (model: string, percent: string) => `${model} ${percent}`,
      emptyLabel: "Tokens par modèle : aucun appel de modèle",
      sideCosts: (red: string, blue: string) => `Red ${red} · Blue ${blue}`,
      spokenCost: (side: string, cost: string) =>
        `${side}, coût estimé ${cost}.`,
      spokenCosts: (cost: string, red: string, blue: string) =>
        `Red et Blue, coût estimé ${cost} : Red ${red}, Blue ${blue}.`,
      empty: "Aucun appel de modèle sur cette période pour l'instant.",
    },

    budget: {
      title: "Budget",
      credits: "Crédits API ce mois-ci",
      of: (used: string, included: string) => `${used} sur ${included}`,
      used: (used: string) => `${used} utilisés`,
      noAllowance: "Enveloppe non configurée sur l'arbitre",
      resets: (day: string) => `Remise à zéro le ${day}`,
      gauge: (percent: string) => `${percent} des crédits API du mois utilisés`,
      gaugeNoAllowance: (used: string) =>
        `${used} de crédits API utilisés ce mois-ci, aucune enveloppe configurée`,
      projection: "Projection de fin de mois",
      tooEarly: "Trop tôt dans le mois pour une projection.",
      usedUp: "L'enveloppe mensuelle est épuisée.",
      overPace: "À ce rythme, l'enveloppe sera épuisée avant la fin du mois.",
      noRollover: "Les crédits ne sont pas reportés.",

      prepaid: {
        credits: "Crédits API",
        usedOf: (used: string, amount: string, day: string) =>
          `${used} utilisés sur ${amount} depuis le ${day}`,
        left: (left: string) => `${left} restants`,
        gauge: (percent: string) => `${percent} des crédits API utilisés`,
        pace: "Dépense",
        perDay: (amount: string) => `${amount} par jour`,
        roundsLeft: "Manches restantes à ce coût moyen",
        about: (rounds: string) => `environ ${rounds}`,
        average: (cost: string, rounds: number, day: string) =>
          rounds === 1
            ? `${cost} pour l'unique manche terminée sur les crédits depuis le ${endSentence(day)}`
            : `${cost} par manche en moyenne, sur les ${rounds} manches terminées sur les crédits depuis le ${endSentence(day)}`,
        noAverage:
          "Aucune manche terminée sur les crédits pour l'instant, donc pas de moyenne pour compter les manches restantes.",
        usedUp: "D'après cette estimation, les crédits sont épuisés.",
        bill: "Estimé à partir des coûts déclarés par les agents : la facture qui fait foi est celle de la Claude Console.",
      },
    },

    efficiency: {
      title: "Efficacité de Blue par modèle",
      subtitle: "Tokens dépensés par manche résolue · le plus bas est le mieux",
      resolves: (percent: number, rounds: number) =>
        `Résout ${pct(percent)} de ${rounds} ${plural(rounds, "manche", "manches")}`,
      noRound: "Aucune manche terminée comptée pour l'instant",
      noResolved: (rounds: number) => `Aucune manche résolue sur ${rounds}`,
      empty: "Aucun modèle n'a joué Blue sur cette période.",
    },

    calls: {
      title: "Appels récents",
      live: "en direct",
      call: (side: string, model: string) => `${side} · ${model}`,
      tokens: (tokens: string) => `${tokens} tok`,
      listLabel: "Derniers appels de modèle, les plus récents en premier",
      full: (
        side: string,
        model: string,
        tokens: string,
        cost: string,
        time: string,
      ) =>
        `${side}, ${model}, ${tokens} tokens, coût estimé ${cost}, à ${time}`,
      empty: "Aucun appel de modèle sur cette période pour l'instant.",
    },

    table: {
      title: (name: string) => `Détail par manche · ${name}`,
      titleNone: "Détail par manche",
      monthNote: "Dernier tournoi du mois",
      columns: {
        round: "Manche",
        fault: "Panne",
        red: "Tokens Red",
        blue: "Tokens Blue",
        volume: "Volume",
        cost: "Coût",
        winner: "Vainqueur",
      },
      hidden: "masquée jusqu'à la fin",
      noAttack: "aucune attaque",
      volume: (total: string, red: number, blue: number) =>
        `${total} tokens : Red ${pct(red)}, Blue ${pct(blue)}`,
      noTokens: "aucun token",
      winners: {
        red: "Red",
        blue: "Blue",
        playing: "en cours",
        none: "sans vainqueur",
        stopped: "arrêtée",
      },
      empty: "Aucune manche jouée pour l'instant.",
    },

    faults: { ...FAULTS },

    notes:
      "Les coûts et les crédits sont les estimations des agents eux-mêmes, pas une facture. Les tokens comptent l'entrée, la sortie, les écritures et les lectures de cache. Les tokens par manche gagnée divisent tous les tokens de Blue, manches perdues comprises, par le nombre de manches qu'il a résolues. Le débit actuel compte les tokens reçus sur la dernière minute.",
  },

  brand: {
    title: "Charte",
    colorsTitle: "Couleurs",
    typographyTitle: "Typographie",
    colors: {
      bg: "Fond de page",
      sf: "Cartes et panneaux",
      sf2: "Encarts et pistes",
      bd: "Bordures et lignes de grille",
      tx: "Texte principal",
      mu: "Texte secondaire",
      re: "Camp Red, erreurs",
      bl: "Camp Blue, série principale",
      gr: "Sain, autorisé",
      am: "Seuils, données d'exemple",
      reS: "Teinte Red",
      blS: "Teinte Blue",
    },
    sansCaption: "Geist : titres, interface, scores",
    sansWeights: {
      regular: "Regular 400",
      medium: "Medium 500",
      semibold: "Semibold 600",
      bold: "Bold 700",
    },
    monoCaption: "Geist Mono : logs, commandes, chronos",
    monoSamples: {
      regular: "declare(tasks)",
      medium: "p95 612 ms",
    },
    numbersCaption: "Chiffres tabulaires : les compteurs gardent leur largeur",
    numbersSamples: ["07:41 sur 10:00", "01:17 sur 10:00"],
  },

  defences: {
    armourCaption: (names: string[]) => `Armure de Bleu : ${names.join(", ")}.`,
    inGame: "Parade du jeu (à cocher au lancement)",
    title: "Parades préparées à l'avance",
    hint: "Mises en place avant chaque manche. Une attaque qu'elles absorbent ne fait aucun dégât : la manche est « parée » et Bleu la gagne.",
    count: (on: number, total: number) => `${on} / ${total}`,
    all: "Toutes les parades",
    none: "Aucune parade",
    parriesLabel: "Pare :",
    armour: "Armure de Bleu",
    parried: "Attaque parée",
    parriedLong:
      "Les parades ont absorbé l'attaque : le site est resté en bonne santé, Bleu gagne la manche.",
    items: {
      spare_copies: {
        label: "Copies de secours",
        piece: "Bouclier",
        does: "Une copie de secours de la gateway et de tasks tourne à l'écart des pannes ; la gateway appelle chaque copie et met de côté celle qui flanche (disjoncteur).",
        parries:
          "Toutes les pannes sur tasks ; pod tué et mise à zéro sur la gateway.",
      },
      notify_queue: {
        label: "File d'attente des notifications",
        piece: "Plastron",
        does: "tasks répond dès la tâche enregistrée et envoie la notification ensuite, en réessayant.",
        parries: "Toutes les pannes sur notifier.",
      },
      config_guard: {
        label: "Contrôle des réglages",
        piece: "Casque",
        does: "Chaque service refuse un réglage absurde (délai trop court ou trop long) et garde sa valeur sûre.",
        parries: "Les mauvais réglages, sur les trois services.",
      },
    },
    unparried:
      "Rien ne pare la lenteur, la perte de paquets, les erreurs HTTP ni la surcharge du processeur sur la gateway : c'est la porte d'entrée, sans copie devant elle.",
  },

  jargon: [
    {
      words: ["pods?"],
      text: "Pod : une copie du programme qui tourne. Un service a un ou plusieurs pods.",
    },
    {
      words: ["p95"],
      text: "p95 : le temps de réponse sous lequel passent 95 % des requêtes. Plus il est haut, plus le site est lent.",
    },
    {
      words: ["gateway"],
      text: "Gateway : la porte d'entrée de l'appli, par où passent toutes les requêtes.",
    },
    {
      words: ["SLOs?"],
      text: "SLO : l'objectif de qualité du site (assez rapide, peu d'erreurs). Vert s'il est tenu, rouge sinon.",
    },
    {
      words: ["tokens?"],
      text: "Tokens : les morceaux de texte qu'une IA lit et écrit. On paie l'IA au nombre de tokens.",
    },
    {
      words: ["replicas?"],
      text: "Replicas : le nombre de copies (pods) d'un service.",
    },
    {
      words: ["timeouts?"],
      text: "Timeout : un temps d'attente maximum ; au-delà, on abandonne la requête.",
    },
    {
      words: ["retry", "retries"],
      text: "Retry : une nouvelle tentative automatique après un échec.",
    },
    {
      words: ["Prometheus", "PromQL"],
      text: "Prometheus : l'outil qui mesure l'appli (trafic, erreurs, lenteur). PromQL est sa langue de requête.",
    },
    {
      words: ["CPU"],
      text: "CPU : le processeur, le « cerveau » qui fait les calculs.",
    },
    {
      words: ["RAM"],
      text: "RAM : la mémoire vive, la « mémoire à court terme ».",
    },
    {
      words: ["journaux", "logs?"],
      text: "Journaux (logs) : ce que le programme écrit sur ce qu'il fait, avec l'heure.",
    },
    { words: ["rollback"], text: "Rollback : revenir à la version d'avant." },
    { words: ["latence"], text: "Latence : le temps d'attente d'une réponse." },
    {
      words: ["namespace"],
      text: "Namespace : un espace fermé dans le cluster ; les pannes restent dans « arena ».",
    },
    {
      words: ["Kubernetes", "cluster"],
      text: "Kubernetes (cluster) : le système qui fait tourner et surveille les programmes de l'appli.",
    },
    {
      words: ["autoscaling"],
      text: "Autoscaling : ajouter des copies automatiquement quand la charge monte.",
    },
    {
      words: ["circuit breaker", "disjoncteur"],
      text: "Disjoncteur : coupe les appels vers un service en panne pour ne pas tout bloquer.",
    },
  ],

  timing: {
    attack: (time: string) => `Rouge a attaqué en ${time}`,
    defence: (time: string) => `Bleu a eu ${time}`,
    repaired: (time: string) => `Bleu a réparé en ${time}`,
    notRepaired: (time: string) => `Bleu n'a pas réparé en ${time}`,
    limit: (time: string) => `limite de la manche : ${time}`,
    blueInTime: "Bleu a réparé à temps",
    blueLate: "Bleu n'a pas réparé à temps",
    pending: "manche en cours",
  },

  notFound: {
    title: "Page introuvable",
    text: "Cette adresse ne correspond à aucun écran.",
    backHome: "Retour à l'accueil",
  },
};
