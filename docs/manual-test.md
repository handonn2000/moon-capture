# Release checklist

What a person has to try on a real Mac before a release, because no machine of GitHub has a
meeting, a headset or somebody who looks at the screen. Take about an hour. Note the macOS
version, the Mac and everything that surprised you.

The automatic half is in the workflows: `CI` records the screen, `Rehearsal` uses the whole app
from the first start to the transcript and takes pictures of every state.

## 1. Install and first start

Use a macOS account that has never had the app, or remove its traces first:

```sh
tccutil reset ScreenCapture io.github.handonn2000.mooncapture
tccutil reset Microphone io.github.handonn2000.mooncapture
rm -r ~/Library/Application\ Support/MoonCapture   # settings, history, models
```

- [ ] The disk image opens, and the app starts from the folder for programs
- [ ] The first window explains the two permissions. Both buttons lead to the right question or
      page of System Settings, and the row changes once the permission is there
- [ ] The model downloads. The download goes on after the network was gone for a minute
- [ ] After "Get Started" the icon is in the menu bar and the window is gone
- [ ] Open the copy on the disk image while the other one runs: there is still one icon, and
      its panel opens

- [ ] With an older version and a newer release: the panel offers the new version. One click, and the
      app closes and opens again as the new one, still with all permissions

## 2. Record

- [ ] A window of Zoom, with the sound of Zoom only. Music from another app is not in the file
- [ ] Google Meet in Chrome and in Safari, with the sound of all apps
- [ ] The whole screen, also on a second display
- [ ] The picker opens on the display with the panel. "Cancel" leads back to the panel
- [ ] The movie has no window of MoonCapture in it
- [ ] Pause and resume. The clock stands still, the movie has no gap and stays in sync
- [ ] Mute. The own voice is silent in the movie, the others are not
- [ ] Mute the recorded app next to "Others". Nothing is heard from it, music from another app is,
      and the movie and the transcript have its sound. Try Zoom, Chrome and Safari
- [ ] The app is heard again after the switch, after "Stop and Save", and after `kill -9`
- [ ] The levels move while somebody speaks
- [ ] "Stop sharing" in the menu bar of macOS ends the recording and saves it

## 3. Devices

- [ ] Connect AirPods during the recording. The own voice goes on within a few seconds
- [ ] Take them off again
- [ ] Choose a microphone in the panel that is not the default one
- [ ] Unplug the display that is recorded. The app says what happened and saves

## 4. Transcript

- [ ] Appears next to the movie a few minutes after the end, or the panel says how far it is
- [ ] "Me" and "Others" are right, with headphones and with loudspeakers
- [ ] The times fit the movie, also after a pause
- [ ] The Mac stays usable while the transcript is written, and the fan stays quiet
- [ ] A word from the list of corrections is written as the list says
- [ ] The notification opens the transcript

## 5. When things go wrong

- [ ] `kill -9` during the recording: the movie plays up to the last ten seconds, and the
      transcript is finished
- [ ] Quit during the recording with ⌘Q: the recording is saved first
- [ ] `killall replayd` during the recording ends the service of macOS that captures: the panel
      says that the recording was interrupted, and it goes on
- [ ] Turn the screen permission off in System Settings: the panel says so and helps
- [ ] Close the lid during a transcript: it goes on afterwards
- [ ] A nearly full disk: a warning at 2 GB, and a saved recording at 500 MB

## 6. Look and use

- [ ] Light and dark, and "Reduce transparency" in the accessibility settings
- [ ] Vietnamese and English. No text is cut off
- [ ] VoiceOver reads every control of the panel and of the settings
- [ ] The panel can be used with the keyboard: Tab, Space, Return, Escape
- [ ] Two displays: panel and menu open where the icon was clicked
- [ ] On a MacBook with the camera in the menu bar, fill the bar until our icon has gone. Open the
      app again: the panel opens in the middle and says why

## 7. Three hours

- [ ] Record for three hours while you work, with a transcript
- [ ] Picture and sound are in sync at the end
- [ ] Memory of both programs in Activity Monitor did not grow
- [ ] Note the size of the movie, the energy use and how long the transcript took
