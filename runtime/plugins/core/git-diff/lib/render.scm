;;; core:git-diff — render.scm. See docs/rendering.md.

(define git-diff/*source* "git-diff")

(define (git-diff/pure-addition? hunk)
  (= (hashmap-ref hunk 'old-start-line) (hashmap-ref hunk 'old-end-line)))

(define (git-diff/pure-deletion? hunk)
  (= (hashmap-ref hunk 'new-start-line) (hashmap-ref hunk 'new-end-line)))

;;; Where a hunk's removed lines sit, as a `(kind . line)` pair — see docs/rendering.md's "Anchors".
(define (git-diff/hunk-anchor new-start)
  (if (= new-start 0)
      (cons 'before 0)
      (cons 'after (- new-start 1))))

;; ── Signs ────────────────────────────────────────────────────────────────────

;;; See docs/rendering.md for the gutter-slot ordering this priority buys.
(define git-diff/*sign-priority* 0)

(define (git-diff/line-signs new-start new-end text scope)
  (list (hashmap (make-default-comparator) 'line new-start 'end-line new-end 'text text 'scope scope)))

;;; One `diff-buffer-lines` hunk -> a list of `set-signs!` entries — see docs/rendering.md.
(define (git-diff/hunk->signs hunk)
  (let ([new-start (hashmap-ref hunk 'new-start-line)]
        [new-end (hashmap-ref hunk 'new-end-line)])
    (cond
      [(git-diff/pure-deletion? hunk)
       (let ([anchor (git-diff/hunk-anchor new-start)])
         (list (hashmap (make-default-comparator)
                        'line (cdr anchor)
                        'text (if (eq? (car anchor) 'before) "▔" "▁")
                        'scope "diff.minus")))]
      [(git-diff/pure-addition? hunk) (git-diff/line-signs new-start new-end "+" "diff.plus")]
      [else (git-diff/line-signs new-start new-end "~" "diff.delta")])))

;;; Registers first regardless of `signs` — see docs/rendering.md's "Signs".
(define (git-diff/render-signs! pane signs)
  (register-sign-source! pane git-diff/*source* git-diff/*sign-priority*)
  (set-signs! pane git-diff/*source* signs))

;; ── Inline: deleted lines + word highlights ─────────────────────────────────
;; See docs/rendering.md.

(define (git-diff/virtual-line-hash text anchor segments)
  (let ([base (hashmap (make-default-comparator) 'line (cdr anchor) 'text text 'side (car anchor) 'scope "diff.minus.line")])
    (if (null? segments) base (hashmap-set base 'segments segments))))

;;; `span`'s `start-key`/`end-key` pair, with a theme scope.
(define (git-diff/word-span start-key end-key span scope)
  (hashmap (make-default-comparator) start-key (hashmap-ref span start-key) end-key (hashmap-ref span end-key) 'scope scope))

;;; One virtual line per old line, each carrying the `spans` that name its line — see docs/rendering.md.
(define (git-diff/old-lines->virtual-lines old-lines spans anchor first-line)
  (let loop ([olds old-lines] [spans spans] [line first-line] [acc '()])
    (if (null? olds)
        (reverse acc)
        (let-values ([(mine rest) (span (lambda (s) (= (hashmap-ref s 'line) line)) spans)])
          (loop (cdr olds) rest (+ line 1)
                (cons (git-diff/virtual-line-hash
                        (car olds) anchor
                        (map (lambda (s)
                               (git-diff/word-span 'start-char-col 'end-char-col s "diff.minus.word"))
                             mine))
                      acc))))))

;;; One hunk -> `(virtual-lines . spans)` for `render-inline!` — see docs/rendering.md.
(define (git-diff/hunk-inline-data hunk)
  (if (git-diff/pure-addition? hunk)
      (cons '() '())
      (let* ([words (or (hashmap-ref hunk 'words) (hashmap (make-default-comparator) 'old '() 'new '()))]
             [anchor (git-diff/hunk-anchor (hashmap-ref hunk 'new-start-line))])
        (cons (git-diff/old-lines->virtual-lines
                (hashmap-ref hunk 'old-lines) (hashmap-ref words 'old) anchor (hashmap-ref hunk 'old-start-line))
              (map (lambda (span)
                     (git-diff/word-span 'start-char 'end-char span "diff.plus.word"))
                   (hashmap-ref words 'new))))))

;;; Two setter calls, not one — see docs/rendering.md.
(define (git-diff/render-inline! pane source hunks)
  (let* ([results (map git-diff/hunk-inline-data hunks)]
         [virtual-lines (append-map car results)]
         [spans (append-map cdr results)])
    (set-virtual-lines! pane source virtual-lines)
    (set-extra-highlights! pane source spans)))

;; ── Line background tint ─────────────────────────────────────────────────────

(define (git-diff/hunk->line-bgs hunk)
  (if (git-diff/pure-deletion? hunk)
      '()
      (list (hashmap (make-default-comparator)
                     'line (hashmap-ref hunk 'new-start-line) 'end-line (hashmap-ref hunk 'new-end-line)
                     'scope (if (git-diff/pure-addition? hunk) "diff.plus.line" "diff.delta.line")))))

(define (git-diff/render-line-bgs! pane source hunks)
  (set-line-backgrounds! pane source (append-map git-diff/hunk->line-bgs hunks)))

;;; Inline rendering under `source`; the one entry point for any plugin's hunks — see docs/rendering.md.
(define (git-diff/render-diff! pane source hunks)
  (git-diff/render-inline! pane source hunks)
  (git-diff/render-line-bgs! pane source hunks))
