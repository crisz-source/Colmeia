//! Bytes reais do diálogo de confiança, capturados do Claude Code 2.1.270
//! num PTY (ver docs/worklog/2026-10-15-f2-status-dos-agentes.md). A TUI
//! posiciona cada palavra com CSI `G` em vez de espaços.

use colmeia_core::TrustDetector;

const REAL: &[u8] = include_bytes!("fixtures/trust-dialog-claude-2.1.270.bin");

#[test]
fn reconhece_o_dialogo_real_inteiro() {
    assert!(TrustDetector::default().feed(REAL));
}

#[test]
fn reconhece_o_dialogo_real_chegando_em_pedacos_de_qualquer_tamanho() {
    for size in [1, 3, 7, 64] {
        let mut d = TrustDetector::default();
        let hits = REAL.chunks(size).filter(|c| d.feed(c)).count();
        assert_eq!(hits, 1, "blocos de {size} bytes");
    }
}
