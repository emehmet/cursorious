# Cursorious

**Fast & Cursorious: macOS’ta yapay zekâ için çabuk eller.**

[English](README.md) (ayrıntılar, ölçümler ve bütün sınırlar orada)

Cursorious, menü çubuğunda duran küçük bir uygulamadır. Claude Code gibi bir yapay zekâ
onunla Mac’indeki uygulamaları [MCP](https://modelcontextprotocol.io) üzerinden kullanır.
Pencereyi ekran görüntüsü yerine yazı olarak okur ve birçok adımı tek seferde yapar.

İçinde yapay zekâ modeli yoktur, API anahtarı istemez. Düşünme işini senin kullandığın
yapay zekâ yapar.

## Kurulum

1. [Son sürümden](https://github.com/emehmet/cursorious/releases/latest)
   `Cursorious-SÜRÜM.dmg` dosyasını indir, aç ve **Cursorious**’u Uygulamalar klasörüne
   sürükle. Apple silicon işlemcili bir Mac gerekir.
2. Uygulamayı aç. Sistem Ayarları > Gizlilik ve Güvenlik > Erişilebilirlik bölümünde
   **Cursorious**’a izin ver.
3. Menüden **“Kurulum metnini kopyala”** seç ve metni kullandığın yapay zekânın sohbetine
   yapıştır. Eklemeyi o yapar.

Elle eklemek istersen, Claude Code için:

```bash
claude mcp add --scope user cursorious -- /Applications/Cursorious.app/Contents/MacOS/cursorious --mcp
```

Codex için:

```bash
codex mcp add cursorious -- /Applications/Cursorious.app/Contents/MacOS/cursorious --mcp
```

Claude masaüstü uygulamasında
`~/Library/Application Support/Claude/claude_desktop_config.json`, Cursor’da
`~/.cursor/mcp.json` dosyasına, oradaki diğer sunucuları silmeden şunu ekle. Sonra
uygulamayı tamamen kapatıp aç:

```json
{
  "mcpServers": {
    "cursorious": {
      "command": "/Applications/Cursorious.app/Contents/MacOS/cursorious",
      "args": ["--mcp"]
    }
  }
}
```

Biz Cursorious’u Claude Code ile kullanıyoruz. Diğerlerinin satırları kendi belgelerine göre
yazıldı, tarafımızdan denenmedi.

## Sen çalışırken arkada çalışır

Yapay zekâ tek bir pencerede çalışır. O pencere yerinde kalır, başka pencerelerin altında
olsa da olur. Senin pencerenin yeri, faren ve klavyen sende kalır. Köşedeki işaret nerede
çalıştığını gösterir. İzlemek istersen işarete tıkla: o pencere ya da Chrome sekmesi önüne
gelir, yapay zekâ çalışmaya devam eder.

Sürüklemek gibi bazı adımlar arkada yapılamaz. O zaman Cursorious bütün ekranı kullanmak
için sana sorar.

**Durdurmak için Esc’e iki kez bas** ya da “Durdur” düğmesine tıkla. Verdiğin izinler de
geri alınır.

## Chrome’da tek sekme

Google Chrome’da yapay zekâ kendi sekmesinde çalışır, sen aynı pencerede başka sekmede devam
edersin. Bağlamak için menüden “Chrome’u bağla…” seç ve gösterilen dört adımı izle.

## Sana ne sorulur

- Her uygulama ve Chrome’daki her site, ilk kullanımda.
- Silme, gönderme ve ödeme gibi riskli adımlar, her seferinde. Chrome sekmesindeki
  bir düğme listedeyse ve sayfa listeyi belirtiyorsa hangi satırda olduğu da yazar.
- Bir sayfaya dosya verilmeden önce, her seferinde.

“Hepsine izin ver, sorma” bu soruları kapatır. Şunlar o zaman da sorulur: bütün ekranı
kullanmak, sayfanın kendi evet-hayır sorusu, kaydedilmemiş yazısı olan sayfadan çıkmak ve
bir sayfaya `.env` ya da `.ssh` gibi gizli bir dosya vermek.

45 saniye içinde yanıt vermezsen hayır sayılır. Terminal, parola yöneticileri, Sistem
Ayarları ve Cursorious’un kendisi hiç kullanılamaz.

## Ne yaptığını gör

Menüdeki **“Yapay zekâ ne yaptı…”** son 200 işi gösterir: ne zaman, nerede, neye bastı ya da
basacaktı, sana ne soruldu, nasıl bitti. Yapay zekânın yazdığı metinler ayrıca
yazılmaz, ama bir adın ya da sorunun içinde geçebilir. Liste yalnızca bellekte durur ve
Cursorious kapanınca silinir.

## Bilmen gerekenler

- Bunlar önlemdir, tam koruma değildir. Riskli düğmeler adından tanınır; adı alışılmadık
  olan ya da yalnızca simgeden oluşan bir düğme gözden kaçabilir.
- Okunan her şey kullandığın yapay zekâya, oradan da çoğu zaman onu sunan şirkete gider.
  Paylaşmak istemediğin uygulamaya izin verme.
- Pencerelerdeki yazılar yapay zekâyı kandırmaya çalışabilir. Ne yaptığına göz at.
- Şimdiye kadar yalnızca tek bir Mac’te denendi.

Sınırların tamamı [İngilizce README](README.md#limits-you-should-know) içinde, gizlilik
metni [PRIVACY.md](PRIVACY.md) dosyasında (İngilizce). Lisans: [MIT](LICENSE).
