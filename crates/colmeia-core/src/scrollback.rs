use std::collections::VecDeque;

/// Últimos N bytes de saída de um painel.
///
/// Existe para que uma tela nova (aba destacada numa janela, reconexão)
/// consiga redesenhar o painel sem reiniciar o processo.
#[derive(Debug)]
pub struct Scrollback {
    buf: VecDeque<u8>,
    capacity: usize,
}

impl Scrollback {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: VecDeque::with_capacity(capacity.min(64 * 1024)),
            capacity,
        }
    }

    pub fn push(&mut self, data: &[u8]) {
        if self.capacity == 0 {
            return;
        }
        // Um bloco maior que a capacidade inteira só pode deixar o seu final.
        let data = &data[data.len().saturating_sub(self.capacity)..];
        let overflow = (self.buf.len() + data.len()).saturating_sub(self.capacity);
        self.buf.drain(..overflow);
        self.buf.extend(data);
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.buf.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_tudo_abaixo_da_capacidade() {
        let mut s = Scrollback::new(10);
        s.push(b"abc");
        s.push(b"def");
        assert_eq!(s.snapshot(), b"abcdef");
    }

    #[test]
    fn descarta_o_inicio_ao_estourar() {
        let mut s = Scrollback::new(5);
        s.push(b"abc");
        s.push(b"defg");
        assert_eq!(s.snapshot(), b"cdefg");
    }

    #[test]
    fn bloco_maior_que_a_capacidade_fica_so_com_o_final() {
        let mut s = Scrollback::new(4);
        s.push(b"x");
        s.push(b"0123456789");
        assert_eq!(s.snapshot(), b"6789");
    }

    #[test]
    fn capacidade_zero_nao_guarda_nada() {
        let mut s = Scrollback::new(0);
        s.push(b"abc");
        assert!(s.is_empty());
    }
}
