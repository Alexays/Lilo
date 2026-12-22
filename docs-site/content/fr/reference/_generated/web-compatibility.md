## API web [#web-apis]

Stitch implémente environ deux tiers des interfaces que Chrome 156 donne à une fenêtre. `docs/API_COVERAGE.md`, dans le dépôt de Stitch, les compte par domaine. Ce que l'on remarque :

### Vidéo protégée (DRM) [#protected-video-drm]

- **FairPlay** (`com.apple.fps`) et ClearKey fonctionnent. Un canvas ne peut pas lire les images protégées.
- **Widevine et PlayReady :** rejetés avec `NotSupportedError`. Un service qui ne propose que Widevine à ses navigateurs Mac n'est pas lu.
- **Aucune licence persistante :** les téléchargements hors ligne dans les applications web de streaming ne sont pas disponibles.

### Fichiers vidéo et audio [#video-and-audio-files]

- `MediaSource` accepte MP4 (H.264, HEVC, VP9, AV1, AAC, Opus) et WebM (VP9, Opus). VP8 et Vorbis n'ont pas de décodeur système.
- Un simple fichier MP4, MP3, WAV, FLAC, Ogg ou AAC est lu une fois complet, jusqu'à 64 Mo. Un fichier `.webm` ne l'est pas.
- Les commandes propres à une vidéo sont un bouton de lecture et une barre de position.

### Clés d'accès et WebAuthn [#passkeys-and-webauthn]

- **État :** non implémenté. Le moteur répond comme Chrome sur un ordinateur sans authentificateur, si bien qu'un site propose ses autres moyens de se connecter.
- **Conséquences :** un compte dont le seul second facteur est une clé d'accès ou une clé de sécurité ne peut pas se connecter.

### Image dans l'image [#picture-in-picture]

- **Non pris en charge sur les pages web :** ni celui de `<video>` ni Document Picture-in-Picture : Lilo n'a pas de fenêtre pour eux, et `document.pictureInPictureEnabled` vaut false.

### Interfaces manquantes [#missing-interfaces]

- **Périphériques :** Web Serial, WebUSB, WebHID et Web MIDI.
- **Voix :** `speechSynthesis` et la reconnaissance vocale.
- **Autres :** `PaymentRequest`, `EyeDropper`, `MediaRecorder`, `BarcodeDetector`, WebXR et l'IA intégrée de Chrome. Les sites qui testent leur présence se rabattent sur une autre solution ou masquent la fonctionnalité.

### Gestionnaires de protocole (`navigator.registerProtocolHandler`) [#protocol-handlers-navigatorregisterprotocolhandler]

- **État :** non implémenté. Un lien `mailto:` ouvre l'app que macOS attribue au schéma ; tout autre lien non web ouvre son app après une demande de Lilo.

### Web Push et service workers [#web-push-and-service-workers]

- **Pas de Web Push :** un site ne peut pas notifier lorsqu'aucune de ses pages n'est ouverte. Les notifications qu'affiche une page ou son worker fonctionnent.
- **Les service workers** servent les pages hors ligne. `clients.openWindow()`, `WindowClient.focus()`, la synchronisation en arrière-plan et le préchargement de navigation manquent.

### Partage d'écran [#screen-sharing]

- Le `getDisplayMedia` d'une page affiche le sélecteur d'onglets de Lilo, ou celui du système pour un écran ou une fenêtre. Un onglet partagé n'a pas de son.

### Espaces privés [#private-spaces]

- Un espace privé a un seul ensemble de cookies, de stockage et de service workers, que ses onglets partagent et qui disparaît à la fermeture de l'espace, comme les fenêtres de navigation privée de Chrome partagent le leur.

### Signaux de confidentialité [#privacy-signals]

- `navigator.globalPrivacyControl` vaut true, un membre qui manque à Chrome. `hardwareConcurrency` et `deviceMemory` valent 8, quel que soit l'équipement du Mac.

## Limitations connues [#known-limitations]

### Extension Mots de passe iCloud [#icloud-passwords-extension]

- **Symptôme :** l'extension « Mots de passe iCloud » ne parvient pas à se connecter à son assistant dans Lilo.
- **Cause profonde :** l'assistant est un hôte de messagerie native, que Lilo ne démarre pas. Celui d'Apple n'accepte en outre que les navigateurs d'une liste fixe, ou une app détenant l'habilitation `com.apple.developer.web-browser.public-key-credential`.
- **Traitement par Lilo :** aucun.

### Aucune liste de sites dangereux [#no-list-of-dangerous-sites]

- **Symptôme :** Lilo n'avertit pas avant un site connu d'hameçonnage ou de logiciels malveillants.
- **Cause profonde :** le moteur n'a pas Safe Browsing, et interroger un tel service lui enverrait ce que vous visitez.
- **Traitement par Lilo :** les listes du bloqueur de contenu arrêtent beaucoup de ces sites.
