# Conversor Rápido

Conversor de arquivos para Windows: Word, PDF, Markdown, HTML, Excel, CSV, JPG, PNG e WebP em um só lugar. Funciona sem internet, sem login e sem enviar seus arquivos para ninguém.

![Tela inicial do Conversor](docs/tela-inicial.png)

## Baixar

**[Baixar o instalador para Windows](../../releases/latest/download/Conversor_1.0.0_x64-setup.exe)** (7 MB, 64 bits)

Abra o arquivo baixado e siga as telas. O Windows pode avisar que o programa é desconhecido, porque ele não tem assinatura digital paga. Nesse caso, clique em **Mais informações** e em **Executar assim mesmo**.

Testado no Windows 11. No Windows 10 pode ser preciso instalar o WebView2, da Microsoft.

## O que ele converte

| De | Para |
|:-|:-|
| Word (.docx) | PDF, Markdown |
| PDF | Word, Markdown, JPG, PNG |
| Markdown (.md) | PDF, Word |
| HTML | PDF, Markdown |
| Excel (.xlsx) | CSV |
| CSV | Excel |
| JPG, PNG, WebP | entre si e para PDF |

## Como funciona

1. Arraste os arquivos para a janela.
2. Escolha o formato de cada um.
3. Clique em **Converter**.

O resultado fica na mesma pasta do original, que nunca é alterado nem substituído. Também dá para juntar várias imagens em um só PDF.

## Limites

- Conversões a partir de PDF podem perder parte da formatação.
- PDF escaneado não vira texto; o programa avisa.
- Word para PDF usa o Microsoft Word, se estiver instalado. Sem ele, usa um conversor interno e o visual pode mudar.

## Para desenvolvedores

Quem só quer usar não precisa disto. Para gerar o instalador, precisa de Windows 64 bits, [Node.js](https://nodejs.org), [Rust](https://rustup.rs) e Visual Studio Build Tools (C++).

```powershell
npm install
npm run tauri build
```

O instalador aparece em `src-tauri\target\release\bundle\nsis`.

## Feito com

[Tauri 2](https://tauri.app), Rust e TypeScript. A leitura de PDF usa o [PDFium](https://github.com/bblanchon/pdfium-binaries), com a licença incluída em `src-tauri/recursos`.

## Licença

[MIT](LICENSE): qualquer pessoa pode usar, copiar e modificar, mantendo o aviso de autoria. As bibliotecas de terceiros, como o PDFium, seguem as próprias licenças.
