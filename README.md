# CharlieKirkPomodoro

Application de bureau native écrite en **Rust** (Windows / macOS / Linux) : un Pomodoro
qui surveille ta webcam. Si tu détournes la tête ou les yeux, ou quittes l'écran pendant une session de
travail, l'écran est inondé de memes de Charlie Kirk. Dès que tu regardes de nouveau
l'écran, ça s'arrête.

- **Cycle complet** : 25 min de travail, 5 min de pause, 15 min de pause longue toutes les
  4 sessions. Tout est réglable et conservé d'un lancement à l'autre.
- **Flood par-dessus toutes tes applis**, même quand la fenêtre du Pomodoro est réduite. Il laisse
  passer les clics et ne recouvre jamais la fenêtre de l'appli, pour pouvoir toujours l'arrêter.
- **Pause automatique** si tu t'absentes plus de 2 min ou si l'ordinateur se met en veille.
- **Statistiques du jour** : sessions, temps de concentration, distractions, série de jours.
- **Carillon** à chaque fin de phase et temps restant dans le titre de la fenêtre.
- **Mode sans caméra** : décoche « Surveiller avec la caméra » pour un Pomodoro classique.

Raccourcis (fenêtre de l'appli active) : `Espace` démarrer / pause, `S` phase suivante,
`R` réinitialiser.

La détection (modèles MediaPipe exécutés par `tract`) tourne en local, les modèles sont embarqués
dans le binaire : aucune image de la caméra ne quitte ta machine, pas besoin de connexion.

L'appli mesure la direction de ta tête et de tes yeux. Regarde l'écran au moment où tu appuies sur
Démarrer : cette position sert de référence, puis regarder nettement sur le côté, en bas, en l'air ou
sortir du cadre compte comme « détourner le regard ». Si elle se trompe, clique sur **Recalibrer** ou
change la **Sensibilité** dans les réglages. Les yeux seuls sont moins fiables que la tête, surtout dans
une pièce sombre ou avec des reflets sur des lunettes.

## Installer (Windows)

Télécharge **CharlieKirkPomodoro-Setup.exe** dans la page
[Releases](https://github.com/SyanCode/CharlieKirkPomodoro/releases/latest), lance-le et
suis l'assistant. Il installe l'appli avec yt-dlp et ffmpeg (rien d'autre à installer) ; autorise la
caméra si Windows le demande. Windows SmartScreen peut afficher un avertissement car
l'installateur n'est pas signé : « Informations complémentaires » puis « Exécuter quand même ».

## Compiler soi-même / autres systèmes


Il faut [Rust](https://rustup.rs) (stable). Sous Linux, installe aussi les en-têtes ALSA
(`libasound2-dev` sur Debian/Ubuntu).

```bash
cargo run --release
```

Le binaire autonome est dans `target/release/charliekirkpomodoro` (`.exe` sous Windows).
Copie-le où tu veux : c'est tout ce qu'il faut. Le workflow GitHub Actions
(`.github/workflows/build.yml`) produit aussi les binaires Windows, macOS et Linux.

Sous macOS, autorise l'accès caméra au premier lancement.

## Confidentialité et désinstallation

La caméra n'est allumée que pendant une session de travail (elle s'éteint pendant les pauses et
quand le minuteur est arrêté), uniquement pour savoir si tu regardes l'écran : rien n'est enregistré ni envoyé, et rien n'est téléchargé sans ton accord.
Désinstaller est sans risque : Paramètres Windows > Applications (ou Menu Démarrer >
Désinstaller), glisser l'appli dans la corbeille sous macOS, `sudo apt remove charliekirkpomodoro`
sous Linux. L'installateur Windows propose de garder ou supprimer tes memes, réglages et
statistiques à ce moment-là.

L'icône (`assets/icon.*`) est générée par `tools/make_icon.py` à partir d'une photo.

## Mises à jour

Au démarrage, l'appli demande à GitHub quelle est la dernière version (aucune donnée personnelle
envoyée) et affiche un bandeau si une version plus récente existe. Sous Windows, « Télécharger et
installer » récupère et lance le nouvel installateur ; ailleurs, la page de téléchargement s'ouvre.
Le bouton « Vérifier les mises à jour » (section « Outils et mises à jour ») le fait à la
demande, et « Vérifier les outils » affiche l'état de yt-dlp, ffmpeg et ffprobe avec la raison d'un
éventuel problème. Chaque push de code sur `main` publie automatiquement une nouvelle version
(`1.0.<numéro>`) dans les Releases.

## Assets par défaut

Au premier lancement, l'appli te **demande** si tu veux télécharger sur ta machine (rien n'est dans le dépôt) des assets
par défaut dans le dossier des memes : 5 images, 3 vidéos (phonk, funk, phonk slowed + reverb) et
une piste audio (à partir de 0:42). La liste est dans `src/defaults.rs`. Le bouton
**Télécharger les memes par défaut** relance le téléchargement (les fichiers déjà présents
sont conservés). Les images n'ont besoin de rien ; les vidéos et l'audio nécessitent
[yt-dlp](https://github.com/yt-dlp/yt-dlp) et [ffmpeg](https://ffmpeg.org/download.html) dans le PATH.
Tu peux supprimer, remplacer ou ajouter des fichiers librement.

## Memes, vidéos et son

Dans la section « Memes », clique sur **Ouvrir le dossier** et dépose-y tes fichiers : ils sont pris
en compte dès que tu reviens sur l'appli. **Tester (5 s)** montre le résultat sans attendre.

| Type | Formats | Comportement |
|---|---|---|
| Images | png, jpg, gif, webp (GIF = image fixe) | affichées en flood |
| Vidéos | mp4, webm, mov, mkv, avi | lues **avec leur son**, en boucle (3 vidéos simultanées max) |
| Audio de fond | mp3, wav, ogg, flac | joué en boucle pendant le flood |

À chaque flood, s'il y a à la fois des vidéos et de l'audio, l'appli tire au sort : soit les
vidéos (avec leur son), soit la musique de fond, pour ne jamais superposer les deux.
S'il n'y a que des images et un fichier audio, la musique joue toujours. Les vidéos
nécessitent `ffmpeg` (et `ffprobe`) pour la lecture. Sans aucun fichier, des cartes texte
générées sont utilisées.

## Réglages

Tout se règle dans l'appli, section « Réglages » : durées, enchaînement automatique, tolérance
avant les memes, pause automatique, choix de la caméra, carillon et volume. Ils sont enregistrés
dans `settings.json` (dossier de configuration de l'appli), les statistiques dans `stats.json`.

Les angles tolérés sont dans `src/attention.rs`.

Limites connues : le flood couvre l'écran principal seulement. Sous Linux, il a besoin de X11 ou
de XWayland (utilisé automatiquement) et d'un compositeur pour la transparence.

## Code

| Fichier | Rôle |
|---|---|
| `app.rs` | état de l'appli et logique à chaque image |
| `ui.rs` | fenêtre principale |
| `flood.rs` | fenêtre des memes |
| `timer.rs`, `guard.rs` | cycle Pomodoro, délai avant le flood |
| `vision.rs` | capture de la webcam |
| `gaze.rs`, `attention.rs` | direction du regard, décision « regarde l'écran ou non » |
| `settings.rs`, `stats.rs`, `store.rs` | réglages, statistiques, fichiers JSON |
| `memes.rs`, `video.rs`, `audio.rs` | contenus affichés et joués |
| `defaults.rs`, `deps.rs`, `update.rs` | téléchargements, outils externes, mises à jour |
