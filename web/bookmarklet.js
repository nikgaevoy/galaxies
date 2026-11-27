/* Bookmarklet for puzzle-galaxies.com: copies the helper's code of the open
   puzzle with the player's progress, galaxies:W:H:TASK:PROGRESS. The build
   turns this file into a javascript: URL, so no line comments here. */
(function () {
	try {
		var G = window.Game;
		var get = function (k) {
			return G && G.getSetting ? G.getSetting(k) : undefined;
		};
		var task = get("task") || window.task;
		var w = get("puzzleWidth");
		var h = get("puzzleHeight");
		if (!w || !h) {
			var m = document.documentElement.innerHTML.match(/puzzleWidth: (\d+), puzzleHeight: (\d+)/);
			if (m) {
				w = +m[1];
				h = +m[2];
			}
		}
		if (!task || !w || !h) {
			alert("Galaxies: no puzzle found on this page");
			return;
		}
		var s = G && G.currentState;
		var p = "";
		if (s && s.cellHorizontalStatus && s.cellVerticalStatus) {
			var v = function (x) {
				return x === 1 ? "1" : x === 2 ? "2" : "0";
			};
			for (var r = 1; r < h; r++) for (var c = 0; c < w; c++) p += v(s.cellHorizontalStatus[r][c]);
			for (var r2 = 0; r2 < h; r2++) for (var c2 = 1; c2 < w; c2++) p += v(s.cellVerticalStatus[r2][c2]);
		}
		var code = "galaxies:" + w + ":" + h + ":" + task + (/[12]/.test(p) ? ":" + p : "");
		var show = function () {
			prompt("Galaxies helper code / код для помощника:", code);
		};
		if (navigator.clipboard && navigator.clipboard.writeText) {
			navigator.clipboard.writeText(code).then(function () {
				alert("Galaxies: code copied / код скопирован");
			}, show);
		} else {
			show();
		}
	} catch (e) {
		alert("Galaxies: " + e);
	}
})();
