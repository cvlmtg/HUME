;;; (hume editor) declarations; see libraries/editor.rs.
(import (scheme base) (scheme eval) (scheme load) (srfi 1) (srfi 128) (srfi 146 hash) (hume fs))
(begin
  (define (debounce ms proc)
    (let ((pending #f))
      (lambda args
        (when pending (cancel-timer! pending))
        (letrec ((id (after! ms (lambda ()
                                  (when (equal? pending id) (set! pending #f))
                                  (apply proc args)))))
          (set! pending id)))))

  (define (debounce-by ms proc #:key (key (lambda (first . rest) first)))
    (let ((pending '()))
      (lambda args
        (let* ((k (apply key args))
               (previous (assoc k pending)))
          (when previous (cancel-timer! (cdr previous)))
          (letrec ((id (after! ms (lambda ()
                                    (let ((current (assoc k pending)))
                                      (when (and current (equal? (cdr current) id))
                                        (set! pending (alist-delete k pending equal?))))
                                    (apply proc args)))))
            (set! pending (cons (cons k id) (alist-delete k pending equal?))))))))

  (define (%activate-plugin-inline! plugin entry)
    (let ((path (%begin-lazy-activation! plugin entry)))
      (when path
        (guard (e (#t (%finish-lazy-activation! (%error-report e))))
          (%load-into-environment path plugin)
          (%finish-lazy-activation! #f)))))

  (define (%load-into-environment path owner)
    (let* ((made (%environment owner))
           (environment (car made)))
      (when (cdr made)
        (eval (cdr made) environment)
        (%keep-environment! owner environment))
      (load path environment)))

  (define (%load-runtime-script path)
    (%load-into-environment path #f))

  (define (load-plugin! name #:entry (entry #f)
                            #:config (config (hashmap (make-default-comparator)))
                            #:ref (ref #f))
    (when entry
      (error "load-plugin!: takes no #:entry; a plugin's manifest.scm declares its entries"))
    (let ((next (%load-plugin! name config ref)))
      (cond
        ((string? next)
         (guard (e (#t (%finish-manifest-load! name (%error-report e))))
           (%load-into-environment next name)
           (%finish-manifest-load! name #f)))
        (next (%activate-plugin-inline! name #f)))))

  (define (%apply-command! entered name args)
    (let ((depth (%arm-inline-output! name)))
      (dynamic-wind
        (lambda () #t)
        (lambda () (apply (car entered) args))
        (lambda ()
          (dynamic-wind
            (lambda () #t)
            (lambda () (when depth (%restore-inline-output! depth)))
            (lambda () (%leave-command! (cdr entered))))))))

  (define (call! name . args)
    (let ((entered (%enter-command! name)))
      (if entered
          (%apply-command! entered name args)
          (let ((owner (%lazy-command-owner name)))
            (if owner
                (let ((plugin (car owner)) (entry (cadr owner)) (label (caddr owner)))
                  (%activate-plugin-inline! plugin entry)
                  (let ((entered (%enter-command! name)))
                    (cond
                      (entered (%apply-command! entered name args))
                      ((%entry-loaded? plugin entry)
                       (error (string-append "'" name "': plugin '" label
                                             "' loaded but did not define it")))
                      (else
                       (error (string-append "'" name "' unavailable: plugin '" label
                                             "' failed to load"))))))
                (let ((ran (%call-native! name args)))
                  (%finish-paste!)
                  ran))))))

  (define (%call-held-handler handler hold args)
    (apply handler (append args (list (lambda () (%held-done hold))))))

  (define (paste-text! pane text)
    (%paste-text! pane text)
    (%finish-paste!))

  (define (%finish-paste!)
    (when (%start-paste-finish!)
      (for-each (lambda (entry) (%activate-plugin-inline! (car entry) (cadr entry)))
                (%paste-event-plugins))
      (let ((plan (%paste-plan)))
        (%apply-paste! (%paste-answers (car plan) (cadr plan) (caddr plan))))))

  (define (%paste-answers pane requests handlers)
    (map (lambda (request)
           (let loop ((i 0) (text (car request)) (answer #f))
             (if (= i handlers)
                 answer
                 (let ((out (%run-paste-handler i pane text (cadr request))))
                   (if out
                       (loop (+ i 1) out out)
                       (loop (+ i 1) text answer))))))
         requests))

  (define (%run-paste-handler i pane text replaced)
    (let ((entered (%enter-paste-handler! i)))
      (dynamic-wind
        (lambda () #t)
        (lambda ()
          (guard (e (#t (%paste-handler-failed! (error-text e)) #f))
            (%paste-result ((car entered) pane text replaced))))
        (lambda () (%leave-command! (cdr entered))))))

  (define (picker-command-source argv-for #:cwd (cwd #f) #:nul (nul #f)
                                 #:ok-exit-codes (ok-exit-codes '(0)))
    (unless (%callable? argv-for 1)
      (error "picker-command-source: argv-for must be a procedure of one argument (the query)"))
    (lambda (token q)
      (let ((argv (argv-for q)))
        (if argv
            (begin
              (unless (and (list? argv) (not (null? argv)) (string? (car argv)))
                (error "picker-command-source: argv-for must return #f or a non-empty list of strings (argv)"))
              (picker-source-spawn! token (car argv) (cdr argv)
                                    #:cwd cwd #:nul nul #:ok-exit-codes ok-exit-codes))
            (picker-replace! token '())))))

  (define (live-picker! pane keymap #:source source
                        #:prompt (prompt "") #:query (query "")
                        #:debounce-ms (debounce-ms 150)
                        #:truncate (truncate 'head)
                        #:render (render #f)
                        #:on-close (on-close #f))
    (unless (%callable? source 2)
      (error "live-picker!: #:source must be a procedure of two arguments (the picker token and the query)"))
    (unless (and (integer? debounce-ms) (>= debounce-ms 0))
      (error "live-picker!: #:debounce-ms must be a non-negative integer"))
    (let* ((requery (debounce debounce-ms
                              (lambda (token q)
                                (guard (e (#t (picker-replace! token '()) (raise e)))
                                  (source token q)))))
           (token (%live-picker! pane keymap prompt query
                                 (lambda (token q)
                                   (picker-source-stop! token)
                                   (requery token q))
                                 truncate render on-close)))
      (unless (equal? query "")
        (source token query))
      token))

  (define (%language-data-all? ok? items)
    (or (null? items) (and (ok? (car items)) (%language-data-all? ok? (cdr items)))))

  (define (%language-data-file name)
    (let ((runtime (runtime-dir)))
      (and runtime (data-file (path-join runtime "scheme" "languages") name))))

  (define (%language-data-strings? items)
    (and (list? items) (%language-data-all? string? items)))

  (define (%language-data-string-pair? item)
    (and (pair? item) (string? (car item)) (string? (cdr item))))

  (define (%language-data-entry-problem key body)
    (cond
      ((equal? key 'comment-tokens)
       (and (not (%language-data-strings? body)) "comment-tokens must be strings"))
      ((equal? key 'block-comment-tokens)
       (and (not (and (list? body) (%language-data-all? %language-data-string-pair? body)))
            "block-comment-tokens must be (start . end) string pairs"))
      ((equal? key 'language-id)
       (and (not (string? body)) "language-id must be (language-id . \"id\")"))
      ((equal? key 'roots)
       (and (not (%language-data-strings? body)) "roots must be strings"))
      (else (string-append "unknown key " (symbol->string key)))))

  (define (%check-language-data path entries)
    (define (fail reason) (error (string-append path ": " reason)))
    (unless (list? entries) (fail "expected a list of entries"))
    (let loop ((rest entries) (seen '()))
      (unless (null? rest)
        (let ((entry (car rest)))
          (unless (and (pair? entry) (symbol? (car entry)))
            (fail "an entry must start with a key symbol"))
          (let* ((key (car entry))
                 (problem (%language-data-entry-problem key (cdr entry))))
            (when (member key seen)
              (fail (string-append (symbol->string key) " appears twice")))
            (when problem (fail problem))
            (loop (cdr rest) (cons key seen))))))
    entries)

  (define (%bundled-language-config name)
    (let ((path (%language-data-file name)))
      (and path
           (fold (lambda (entry fields) (hashmap-set fields (car entry) (cdr entry)))
                 (hashmap (make-default-comparator))
                 (%check-language-data path (read-data-file path))))))

  (%host-procedures! %activate-plugin-inline! %finish-paste! %call-held-handler
                     %bundled-language-config %load-runtime-script))
