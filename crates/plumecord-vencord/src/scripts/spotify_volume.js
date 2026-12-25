/*
 * Vencord, a Discord client mod
 * Copyright (c) 2023 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

(function () {
  if (location.hostname !== "open.spotify.com" || location.pathname.indexOf("/embed/") !== 0) return;

  const original = Audio.prototype.play;
  Audio.prototype.play = function () {
    this.volume = __VOLUME__ / 100;
    return original.apply(this, arguments);
  };
})();
