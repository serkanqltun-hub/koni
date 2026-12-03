// İngilizce sözlük: her dosya bir bölümün çevirileri (anahtar = Türkçe metin).
import app from "./app";
import night from "./night";
import solo from "./solo";
import home from "./home";
import views from "./views";
import panels from "./panels";
import misc from "./misc";
import rust from "./rust";
import skip from "./skip";
import roomHistory from "./roomHistory";
import brk from "./break";
import movieNight from "./movieNight";
import recap from "./recap";
import sport from "./sport";
import { PATTERNS } from "./patterns";

export const EN: Record<string, string> = { ...misc, ...panels, ...views, ...home, ...night, ...solo, ...app, ...rust, ...skip, ...roomHistory, ...brk, ...movieNight, ...recap, ...sport };
export { PATTERNS };
