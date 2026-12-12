// The initials badge of the board's avatar() (design/evolgit-desktop/01-workbench.html), without its demo portraits:
// initials of the first two words, a colour picked by a hash of the name, and black or white ink for contrast.
const colors = ["#34326a", "#b9dbcf", "#6a3a2a", "#c4cee1"];

export interface AvatarBadge { initials: string; background: string; ink: "#000" | "#fff" }

const linear = (hex: string) => {
  const channel = parseInt(hex, 16) / 255;
  return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
};

export function avatarBadge(name: string): AvatarBadge {
  const identity = name.normalize("NFC").trim().toLowerCase();
  const words = identity.match(/\p{L}+/gu) ?? ["U"];
  const initials = [...words.slice(0, 2).map((word) => [...word][0]).join("").toUpperCase()].slice(0, 2).join("");
  const hash = [...identity].reduce((sum, char) => (Math.imul(sum, 31) + (char.codePointAt(0) ?? 0)) >>> 0, 0);
  const background = colors[hash % colors.length] ?? "#34326a";
  const [r = 0, g = 0, b = 0] = (background.slice(1).match(/../g) ?? []).map(linear);
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return { initials, background, ink: (luminance + 0.05) / 0.05 > 1.05 / (luminance + 0.05) ? "#000" : "#fff" };
}
