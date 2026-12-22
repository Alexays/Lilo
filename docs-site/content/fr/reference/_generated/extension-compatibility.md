## Extensions Chrome [#chrome-extensions]

Manifest V3 uniquement. Stitch exécute l'extension elle-même (scripts de contenu, worker, pages, stockage, messagerie, règles réseau), et Lilo répond aux appels qui ont besoin de ses onglets, de ses fenêtres et de son interface ([docs/ARCHITECTURE.md](https://github.com/Alexays/Lilo/blob/main/docs/ARCHITECTURE.md#extension-architecture)).

### Différences d'API [#api-differences]

- **Espaces de noms manquants :** Lilo n'y répond pas encore, si bien que ces appels échouent avec « is not available » : `browsingData`, `downloads`, `identity`, `idle`, `notifications`, `power`, `readingList`, `search`, `sessions`, `system.*`, `tabGroups`, `topSites` et `tts`.
- **bookmarks et history** ne fonctionnent que depuis les espaces ordinaires : depuis un espace privé, ils échouent.
- **Messagerie native :** `runtime.connectNative` et `sendNativeMessage` n'atteignent aucun hôte, si bien qu'une extension qui a besoin de son app de bureau (le déverrouillage d'un gestionnaire de mots de passe, par exemple) fonctionne sans elle ou pas du tout. Voir [Extension Mots de passe iCloud](/reference/web-compatibility#icloud-passwords-extension).
- **Les espaces comme fenêtres :** chaque espace est une fenêtre pour les extensions, et un passage d'un espace à un autre un changement de focus de fenêtre. `windows.create` ouvre un onglet dans l'espace à l'écran et renvoie cet espace, `windows.remove` échoue, et `windows.update` ne fait que mettre une fenêtre au premier plan. Un espace qu'aucune fenêtre n'affiche signale l'état `minimized`.
- **Onglets :** `tabs.remove` échoue pour un onglet dont l'espace n'est pas à l'écran. `tabs.move` garde un onglet dans sa section (favoris, épinglés ou ouverts), et `tabs.highlight` active le premier onglet qu'il nomme. `tabs.duplicate` ouvre de nouveau l'adresse de l'onglet, sans son historique. `tabs.onMoved` se déclenche pour chaque onglet dont l'index a changé.
- **Action :** une icône fournie sous forme de pixels (`imageData`) n'est pas dessinée ; une icône fournie sous forme de chemin l'est.
- **Menus contextuels :** les éléments qu'ajoute une extension s'affichent dans le menu Extensions de Lilo, pas dans le menu de la page elle-même.
- **Commandes :** les touches fonctionnent tant que Lilo est l'app active. Les raccourcis propres à Lilo l'emportent sur ceux d'une extension.
- **omnibox, le panneau latéral, les demandes d'autorisation et `debugger`** passent par l'interface propre à Lilo : les suggestions s'affichent dans la barre de commandes, un panneau s'ancre à côté de la page, et une barre nomme les extensions qui déboguent un onglet et les arrête.
- **devtools :** les extensions `devtools_page` ne se chargent pas : DevTools s'exécute dans un profil privé qui lui est propre.
- **Mises à jour :** Lilo recherche de nouvelles versions lorsque vous le demandez, jamais de lui-même. Une mise à jour qui ajoute des autorisations attend votre accord, et une mise à jour qui s'applique recharge aussitôt l'extension, sans `runtime.onUpdateAvailable`.
- **Moment d'exécution des scripts de contenu :** les scripts `document_start` s'exécutent une fois le document analysé, avant les scripts de la page elle-même et la première image. Les scripts `document_idle` attendent l'événement `load` de la fenêtre, si bien qu'ils ne s'exécutent jamais sur une page dont le chargement ne se termine pas.
- **Worker d'extension :** il manque à son objet global les membres d'un service worker (`registration`, `clients`, `skipWaiting`, les événements `install`, `activate` et `fetch`).
- **webRequest :** au plus 256 écouteurs par extension. `onAuthRequired` couvre les sites, pas les proxys.
- **cookies :** `onChanged` signale les changements faits par `cookies`, pas ceux des réponses et des pages.
- **i18n.detectLanguage** ne trouve aucune langue.
- **Espaces privés :** une extension ne s'exécute dans les espaces privés, et ne voit leurs onglets, qu'une fois que vous l'y avez autorisée. Chaque profil a ses propres extensions, cookies et stockage.

La liste propre au moteur va plus loin, jusqu'aux membres individuels : `docs/EXTENSIONS.md` et `docs/LIMITS.md` dans le dépôt Stitch.

### Agent utilisateur et Chrome Web Store [#user-agent-and-the-chrome-web-store]

- **Les pages et les extensions** voient l'identité de Chrome suivie du nom du moteur, comme le fait Edge : `Stitch/<major>` termine `navigator.userAgent`, et `Stitch` est l'une des marques de `navigator.userAgentData`.
- **Le Chrome Web Store** (`chromewebstore.google.com`) est une page web comme les autres : le bouton d'installation de la barre d'adresse installe l'extension qu'affiche la page du store, après que Lilo a nommé les autorisations qu'elle demande.
- **Ce que cela signifie pour vous :** le store et ses conditions sont faits pour Chrome, et Google ne cautionne pas Lilo : Google pourrait modifier le store ou son service de mise à jour de sorte que les installations ou les mises à jour depuis Lilo cessent de fonctionner.

### Gestionnaires de mots de passe [#password-managers]

Lilo ne fournit volontairement **aucun gestionnaire de mots de passe intégré** : le stockage des identifiants et le remplissage automatique sont laissés aux extensions. Un gestionnaire qui se déverrouille par son app de bureau ne peut pas l'atteindre (voir la messagerie native ci-dessus) : connectez-vous plutôt dans l'extension.
