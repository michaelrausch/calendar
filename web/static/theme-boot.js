// Runs before first paint so the page opens in the right theme instead of
// flashing the light default. Uses the theme saved by the app on its last
// visit if that was recent, otherwise guesses from the clock (the same fixed
// hours lib/sun.ts uses without a location). The app takes over once it loads.
(function () {
	var root = document.documentElement;
	var saved = null;
	try {
		saved = JSON.parse(localStorage.getItem('sky') || 'null');
	} catch (e) {
		/* private mode or corrupt value */
	}
	if (saved && saved.theme && Date.now() - saved.at < 20 * 60 * 1000) {
		root.dataset.theme = saved.theme;
		if (saved.sky && saved.sky.length === 3) {
			root.style.setProperty('--sky-top', saved.sky[0]);
			root.style.setProperty('--sky-mid', saved.sky[1]);
			root.style.setProperty('--sky-low', saved.sky[2]);
		}
		return;
	}
	var alwaysDark = false;
	try {
		alwaysDark = JSON.parse(localStorage.getItem('themeMode') || '"auto"') === 'dark';
	} catch (e) {
		/* ignore */
	}
	var d = new Date();
	var m = d.getHours() * 60 + d.getMinutes();
	var theme =
		m >= 345 && m < 435 ? 'dawn' : m >= 435 && m < 1125 ? 'day' : m >= 1125 && m < 1215 ? 'dusk' : 'night';
	var sky = {
		dawn: ['#c3bcea', '#f6c5c0', '#f8e2d8'],
		day: ['#8fbaf0', '#d3e5f8', '#f4efe6'],
		dusk: ['#2c2052', '#8a3a44', '#1d1420'],
		night: ['#070b1c', '#0b0f1f', '#0c0c0e']
	}[theme];
	if (alwaysDark && (theme === 'day' || theme === 'dawn')) {
		theme = 'night';
		sky = ['#132a5c', '#0f1a36', '#0c0c0e'];
	}
	root.dataset.theme = theme;
	root.style.setProperty('--sky-top', sky[0]);
	root.style.setProperty('--sky-mid', sky[1]);
	root.style.setProperty('--sky-low', sky[2]);
})();
