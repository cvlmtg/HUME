;;; core:markdown — state.scm. See docs/architecture.md.

(define md-preview/*buffers* (box (hash)))

(define md-preview/*warned* (box '()))

(define (md-preview/box-insert! table-box key value)
  (set-box! table-box (hashmap-set (unbox table-box) key value)))

(define (md-preview/memo compute)
  (let ([seen (box (hash))])
    (lambda (key)
      (if (hashmap-contains? (unbox seen) key)
          (hashmap-ref (unbox seen) key)
          (let ([value (compute key)])
            (md-preview/box-insert! seen key value)
            value)))))

(define (md-preview/markdown-buffer? pane)
  (equal? (get-buffer-option pane 'language) "markdown"))

;;; Whether `pane` is Markdown with `grammars`, else warns. See docs/architecture.md's "Edits that read the tree".
(define (md-preview/tree-ready? pane what grammars)
  (let ([missing (find (lambda (g) (not (language-has-grammar? g))) grammars)])
    (cond
      [(not (md-preview/markdown-buffer? pane))
       (log! 'warning (string-append "markdown: not a Markdown buffer, so " what " are left alone"))
       #f]
      [missing
       (log! 'warning (string-append "markdown: " what " need the " missing " grammar;"
                                     " run :plum-install-grammar " missing))
       #f]
      [else #t])))

(define-record-type <md-preview/buffer-state>
  (md-preview/buffer-state enabled? generation)
  md-preview/buffer-state?
  (enabled? md-preview/buffer-state-enabled?)
  (generation md-preview/buffer-state-generation))

(define (md-preview/entry pane)
  (hashmap-ref/default (unbox md-preview/*buffers*) (buffer-key pane) #f))

(define (md-preview/put-entry! pane entry)
  (md-preview/box-insert! md-preview/*buffers* (buffer-key pane) entry))

(define (md-preview/track-buffer! pane enabled?)
  (unless (md-preview/entry pane)
    (md-preview/put-entry! pane (md-preview/buffer-state enabled? #f))))

(define (md-preview/remove-buffer! pane)
  (set-box! md-preview/*buffers*
            (hashmap-delete (unbox md-preview/*buffers*) (buffer-key pane))))

(define (md-preview/note-tree! pane)
  (md-preview/put-entry! pane (md-preview/buffer-state
                               (md-preview/buffer-state-enabled? (md-preview/entry pane))
                               (buffer-generation pane))))

(define (md-preview/toggle-enabled! pane)
  (let* ([entry (md-preview/entry pane)]
         [on? (not (md-preview/buffer-state-enabled? entry))])
    (md-preview/put-entry! pane (md-preview/buffer-state on? (md-preview/buffer-state-generation entry)))
    on?))

(define (md-preview/warn-once! name message)
  (unless (member name (unbox md-preview/*warned*))
    (set-box! md-preview/*warned* (cons name (unbox md-preview/*warned*)))
    (log! 'warning message)))
