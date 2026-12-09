;;; core:lsp/diagnostics.scm — diagnostics navigation, drawer, EOL summary, gutter
;;; signs. See docs/decorations.md.

;; ── Helpers ──────────────────────────────────────────────────────────────────

(define (lsp/first-line text)
  (let ((at (string-contains text "\n")))
    (if at (substring text 0 at) text)))

(define (lsp/first-after diags head)
  (or (find (lambda (d) (> (hashmap-ref d 'start-char) head)) diags)
      (car diags)))

(define (lsp/last-before diags head)
  (or (fold (lambda (d found) (if (< (hashmap-ref d 'start-char) head) d found)) #f diags)
      (last diags)))

(define (lsp/diag-jump-to! pane d)
  (lsp/jump-to! (hashmap (make-default-comparator) 'target pane 'char-offset (hashmap-ref d 'start-char))))

;; `pick` is `lsp/first-after` or `lsp/last-before`.
(define (lsp/diag-jump! pane pick)
  (let ((diags (diagnostics-for-buffer pane)))
    (if (null? diags)
        (log! 'info "No diagnostics")
        (let ((target (pick diags (call! "stdlib/cursor-char-offset" (buffer-selections pane)))))
          (lsp/diag-jump-to! pane target)
          (show-popup! (focused-pane) (hashmap-ref target 'message) #:kind 'scrollable)))))

;; ── Commands ─────────────────────────────────────────────────────────────────

(define-command! "lsp/goto-next-diagnostic"
  "Jump to the next diagnostic after the cursor (wraps to the first)."
  (lambda (pane) (lsp/diag-jump! pane lsp/first-after)))

(define-command! "lsp/goto-prev-diagnostic"
  "Jump to the previous diagnostic before the cursor (wraps to the last)."
  (lambda (pane) (lsp/diag-jump! pane lsp/last-before)))

;; The tool the server names on the diagnostic, else the server's own name.
(define (lsp/diag-origin d)
  (let ((source (hashmap-ref d 'source)))
    (if (eq? source 'null) (lsp-server-name (hashmap-ref d 'server)) source)))

(define (lsp/diag-row d)
  (string-append (diagnostic-glyph (hashmap-ref d 'severity)) " "
                 (lsp/format-position (hashmap-ref d 'start-line) (hashmap-ref d 'grapheme-col)) " "
                 (lsp/diag-origin d) ": "
                 (lsp/first-line (hashmap-ref d 'message))))

(define lsp/*diag-drawer* #f)

(define (lsp/diag-select-callback pane)
  (lambda (d drawer)
    (when d
      (lsp/diag-jump-to! pane d))))

(define-typed-command! "diagnostics" ":diagnostics — list this buffer's diagnostics."
  (lambda (pane)
    (let ((diags (diagnostics-for-buffer pane)))
      (if (null? diags)
          (log! 'info "No diagnostics")
          (let ((token (show-drawer-list! pane (lsp/payload-rows lsp/diag-row diags)
                                          (lsp/diag-select-callback pane))))
            (when token
              (set! lsp/*diag-drawer* (hashmap (make-default-comparator) 'key (buffer-key pane) 'token token))))))))

(define (lsp/diag-best-match old new-diags)
  (let ((old-msg (hashmap-ref old 'message))
        (old-sev (hashmap-ref old 'severity))
        (old-line (hashmap-ref old 'start-line)))
    (let loop ((rest new-diags) (i 0) (best #f) (best-dist #f))
      (if (null? rest)
          best
          (let* ((d (car rest))
                 (dist (and (equal? (hashmap-ref d 'message) old-msg)
                            (equal? (hashmap-ref d 'severity) old-sev)
                            (abs (- (hashmap-ref d 'start-line) old-line)))))
            (if (and dist (or (not best-dist) (< dist best-dist)))
                (loop (cdr rest) (+ i 1) i dist)
                (loop (cdr rest) (+ i 1) best best-dist)))))))

(define (lsp/refresh-diagnostics-drawer! pane diags)
  (let ((drawer lsp/*diag-drawer*))
    (when (and drawer (equal? (buffer-key pane) (hashmap-ref drawer 'key)))
      (let ((token (hashmap-ref drawer 'token)))
        (cond
          ((null? diags) (close-drawer! token) (set! lsp/*diag-drawer* #f))
          ((not (lsp/refresh-drawer-list! token lsp/diag-row diags (lsp/diag-select-callback pane)
                  (lambda (selection)
                    (or (lsp/diag-best-match (car selection) diags) (cdr selection)))))
           (set! lsp/*diag-drawer* #f)))))))

;; ── Diagnostic decorations: EOL summary + gutter signs ──────────────────────
;; See docs/decorations.md.

(define lsp/diagnostics-source "lsp-diagnostics")

(define lsp/*sign-priority* 10)

(define (lsp/severity-scope severity)
  (string-append (symbol->string severity) ".diagnostic.inline"))

(define (lsp/more-severe? a b)
  (< (hashmap-ref a 'severity-rank) (hashmap-ref b 'severity-rank)))

(define (lsp/most-severe line-diags)
  (fold (lambda (d best) (if (lsp/more-severe? d best) d best))
         (car line-diags)
         (cdr line-diags)))

(define (lsp/group-by-line diags)
  (if (null? diags)
      '()
      (let loop ((rest (cdr diags))
                 (group (list (car diags)))
                 (groups '()))
        (cond
          ((null? rest)
           (reverse (cons (reverse group) groups)))
          ((equal? (hashmap-ref (car rest) 'start-line) (hashmap-ref (car group) 'start-line))
           (loop (cdr rest) (cons (car rest) group) groups))
          (else
           (loop (cdr rest) (list (car rest)) (cons (reverse group) groups)))))))

(define (lsp/line-group->entry group)
  (let* ((leftmost (car group))
         (n (length group))
         (msg (lsp/first-line (hashmap-ref leftmost 'message)))
         (body (if (> n 1) (string-append "[" (number->string n) "] " msg) msg))
         (text (string-append " " body))
         (scope (lsp/severity-scope (hashmap-ref (lsp/most-severe group) 'severity))))
    (hashmap (make-default-comparator) 'line (hashmap-ref leftmost 'start-line) 'text text 'scope scope)))

;; Most severe first: `set-signs!` gives a shared line to the first entry.
(define (lsp/diagnostic-signs diags)
  (map (lambda (d)
         (hashmap (make-default-comparator)
                  'line (hashmap-ref d 'start-line) 'end-line (hashmap-ref d 'end-line)
                  'text "●" 'scope (symbol->string (hashmap-ref d 'severity))))
       (list-sort lsp/more-severe? diags)))

(define (lsp/refresh-diagnostic-decorations! pane diags)
  (register-sign-source! pane lsp/diagnostics-source lsp/*sign-priority*)
  (set-eol-text! pane lsp/diagnostics-source
    (map lsp/line-group->entry (lsp/group-by-line diags))
    #:hide-on-insert-line (not (get-option "lsp-diagnostics-on-insert-line")))
  (set-signs! pane lsp/diagnostics-source (lsp/diagnostic-signs diags)))

(define (lsp/refresh-diagnostics! pane)
  (let ((diags (diagnostics-for-buffer pane)))
    (lsp/refresh-diagnostic-decorations! pane diags)
    (lsp/refresh-diagnostics-drawer! pane diags)))

(register-hook! 'on-diagnostics-changed lsp/refresh-diagnostics!)

(register-hook! 'on-option-change
  (lambda (key value)
    (when (member key '("lsp-diagnostics-min-severity" "lsp-diagnostics-on-insert-line"))
      (for-each lsp/refresh-diagnostics! (buffers)))))

;; A buffer that stays open after its close — see docs/decorations.md's "Refresh path".
(register-hook! 'on-buffer-close
  (lambda (pane)
    (when (buffer-live? pane)
      (set-eol-text! pane lsp/diagnostics-source '())
      (unregister-sign-source! pane lsp/diagnostics-source)
      (lsp/refresh-diagnostics-drawer! pane '()))))
