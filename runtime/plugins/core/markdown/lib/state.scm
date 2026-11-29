;;; core:markdown — state.scm. See docs/architecture.md.

(provide md-preview/entry md-preview/track-buffer! md-preview/remove-buffer!
         md-preview/note-tree! md-preview/toggle-enabled! md-preview/warn-once!
         md-preview/box-insert! md-preview/memo md-preview/markdown-buffer? md-preview/tree-ready?)

(define md-preview/*buffers* (box (hash)))

(define md-preview/*warned* (box '()))

(define (md-preview/box-insert! table-box key value)
  (let ([table (unbox table-box)])
    (set-box! table-box #f)
    (set-box! table-box (hash-insert table key value))))

;;; `compute`, remembering the value it gives for each argument.
(define (md-preview/memo compute)
  (let ([seen (box (hash))])
    (lambda (key)
      (if (hash-contains? (unbox seen) key)
          (hash-ref (unbox seen) key)
          (let ([value (compute key)])
            (md-preview/box-insert! seen key value)
            value)))))

(define (md-preview/markdown-buffer? pane)
  (equal? (get-buffer-option pane 'language) "markdown"))

;;; Whether `pane`'s buffer is Markdown with every grammar of `grammars`, warning that `what` are left alone
;;; when it is not. See docs/architecture.md's "Edits that read the tree" decision.
(define (md-preview/tree-ready? pane what grammars)
  (let ([missing (findf (lambda (g) (not (language-has-grammar? g))) grammars)])
    (cond
      [(not (md-preview/markdown-buffer? pane))
       (log! 'warning (string-append "markdown: not a Markdown buffer, so " what " are left alone"))
       #f]
      [missing
       (log! 'warning (string-append "markdown: " what " need the " missing " grammar;"
                                     " run :plum-install-grammar " missing))
       #f]
      [else #t])))

(define (md-preview/entry pane)
  (hash-try-get (unbox md-preview/*buffers*) (buffer-key pane)))

(define (md-preview/put-entry! pane entry)
  (md-preview/box-insert! md-preview/*buffers* (buffer-key pane) entry))

(define (md-preview/track-buffer! pane enabled?)
  (unless (md-preview/entry pane)
    (md-preview/put-entry! pane (hash 'enabled? enabled? 'generation #f))))

(define (md-preview/remove-buffer! pane)
  (set-box! md-preview/*buffers*
            (hash-remove (unbox md-preview/*buffers*) (buffer-key pane))))

(define (md-preview/entry-set! pane key value)
  (md-preview/put-entry! pane (hash-insert (md-preview/entry pane) key value)))

(define (md-preview/note-tree! pane)
  (md-preview/entry-set! pane 'generation (buffer-generation pane)))

(define (md-preview/toggle-enabled! pane)
  (let ([on? (not (hash-ref (md-preview/entry pane) 'enabled?))])
    (md-preview/entry-set! pane 'enabled? on?)
    on?))

(define (md-preview/warn-once! name message)
  (unless (member name (unbox md-preview/*warned*))
    (set-box! md-preview/*warned* (cons name (unbox md-preview/*warned*)))
    (log! 'warning message)))
