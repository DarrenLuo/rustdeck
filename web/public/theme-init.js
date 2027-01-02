(function () {
  let savedTheme, savedLocale;
  try {
    savedTheme = localStorage.getItem("rustdeck_theme");
    savedLocale = localStorage.getItem("rustdeck_locale");
  } catch {
    // Use browser preferences when storage is blocked.
  }

  const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  const theme = savedTheme === "dark" || savedTheme === "light"
    ? savedTheme
    : prefersDark ? "dark" : "light";

  const root = document.documentElement;
  root.dataset.theme = theme;
  root.classList.toggle("dark", theme === "dark");
  root.style.colorScheme = theme;
  root.lang = savedLocale === "zh-CN" || savedLocale === "en"
    ? savedLocale
    : navigator.language.toLowerCase().startsWith("zh") ? "zh-CN" : "en";
  document.querySelector('meta[name="theme-color"]').content =
    theme === "dark" ? "#090a0d" : "#f4f5f6";
})();
