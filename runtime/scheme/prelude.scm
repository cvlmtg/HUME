;;; runtime/scheme/prelude.scm — the declarations of the library (hume prelude).
;;; What this is and why call! isn't here: prelude.md, this directory.

(import (scheme base) (srfi 128) (srfi 146 hash) (hume editor) (hume fs))
(begin
  (define-syntax bind-keys!
    (syntax-rules ()
      ((_ mode #:keymap keymap (key cmd) ...)
       (begin (bind-key! mode key cmd #:keymap keymap) ...))
      ((_ mode (key cmd) ...)
       (begin (bind-key! mode key cmd) ...))))

  (define-syntax bind-keys-extend!
    (syntax-rules ()
      ((_ mode #:keymap keymap (key cmd) ...)
       (begin (bind-key-extend! mode key cmd #:keymap keymap) ...))
      ((_ mode (key cmd) ...)
       (begin (bind-key-extend! mode key cmd) ...))))

  (define-syntax unbind-keys!
    (syntax-rules ()
      ((_ mode #:keymap keymap key ...)
       (begin (unbind-key! mode key #:keymap keymap) ...))
      ((_ mode key ...)
       (begin (unbind-key! mode key) ...))))

  (define (configure-statusline! left center right)
    (set-option! "statusline"
                 (hashmap (make-default-comparator) 'left left 'center center 'right right)))

  (define-command! "insert-register"
    "Insert the register named by the next key, or, for f, the buffer's file path and, for p, its directory, relative to the working directory."
    (lambda (pane)
      (on-next-char!
        (lambda (ch)
          (let ([text
                 (cond
                   [(not ch) #f]
                   [(eqv? ch #\f) (buffer-display-path pane #:relative (cwd))]
                   [(eqv? ch #\p)
                    (let ([file (buffer-display-path pane #:relative (cwd))])
                      (and file
                           (let ([dir (path-parent file)])
                             (path-join (if (equal? dir "") "." dir) ""))))]
                   [(register-name? (string ch)) (read-register (string ch))]
                   [else
                    (error (string-append "insert-register: invalid register '" (string ch) "'"))])])
            (when text (paste-text! pane text))))))
    #:repeatable #t)

  (bind-key! 'insert "ctrl-r" "insert-register")
  (bind-key! 'command "ctrl-r" "insert-register"))
