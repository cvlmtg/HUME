// ── mock_host self-tests ─────────────────────────────────────────────────

mod mock_host {
    use super::super::mock_host::MockHost;
    use hume_platform::path::AbsolutePath;
    use hume_scripting::GrammarReg;
    use hume_scripting::host::{CommandWrites, LanguageReads, LanguageWrites};
    use hume_scripting::testing::lazy_stub_owner;

    fn cmd_def(name: &str) -> hume_scripting::ScriptCmdDef {
        hume_scripting::ScriptCmdDef {
            name: name.to_string(),
            doc: String::new(),
            body: hume_scripting::ScriptCmdBody {
                params: hume_scripting::LeadingParams::for_test(0),
                inline_output: false,
                repeatable: false,
                proc: hume_scripting::CallableProc::for_test(),
            },
        }
    }

    #[test]
    fn register_command_rejects_duplicate_name() {
        let mut mock = MockHost::new();
        mock.register_command(cmd_def("dup"))
            .expect("first registration must succeed");

        let err = mock
            .register_command(cmd_def("dup"))
            .expect_err("second registration of the same name must be rejected");
        assert!(
            err.contains("command 'dup' is already defined by"),
            "unexpected message: {err}"
        );
        assert_eq!(
            mock.registered_cmds.len(),
            1,
            "the rejected redefinition must not be recorded"
        );
    }

    #[test]
    fn register_command_overwrites_its_own_lazy_stub() {
        let mut mock = MockHost::new();
        let plugin = hume_scripting::attribution::PluginId::parse("core:test").unwrap();
        let entry = hume_scripting::attribution::EntryId::main(plugin);
        mock.register_lazy_commands(
            &entry,
            &hume_scripting::host::DeclaredNames {
                commands: vec!["bar".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(lazy_stub_owner(&mock, "bar").is_some());

        let mut def = cmd_def("bar");
        def.body.proc = hume_scripting::CallableProc::for_test_registered_in(entry);
        mock.register_command(def)
            .expect("the stub's own plugin body defines over it");

        assert!(
            lazy_stub_owner(&mock, "bar").is_none(),
            "the Lazy stub must be cleared once the real command is defined"
        );
    }

    /// A `GrammarReg` for the two paths these tests vary; `MockHost` reads
    /// only `name`, the library path and the highlights path, so the rest is
    /// fixed.
    fn reg(grammar_path: &std::path::Path, highlights_path: &std::path::Path) -> GrammarReg {
        GrammarReg {
            name: "rust".into(),
            source: hume_core::GrammarSource {
                path: grammar_path.to_path_buf(),
                symbol: "rust_language".into(),
                queries: hume_core::QueryFiles::new(highlights_path.to_path_buf()),
            },
            origin: hume_core::ConfigOrigin::User,
            permit: hume_scripting::OutsidePermit::for_test(),
        }
    }

    #[test]
    fn attach_grammar_rejects_missing_grammar_path() {
        let mut mock = MockHost::new();
        let dir = tempfile::tempdir().unwrap();
        let highlights = dir.path().join("highlights.scm");
        std::fs::write(&highlights, "").unwrap();

        let err = mock
            .attach_grammar(&reg(
                &AbsolutePath::rooted("/no/such/lib.dylib"),
                &highlights,
            ))
            .expect_err("missing grammar path must be rejected");
        assert!(
            err.contains("grammar load failed"),
            "unexpected message: {err}"
        );
        assert!(
            !mock.has_grammar("rust"),
            "a failed attach must not be recorded"
        );
    }

    #[test]
    fn attach_grammar_rejects_missing_highlights_path() {
        let mut mock = MockHost::new();
        let dir = tempfile::tempdir().unwrap();
        let grammar = dir.path().join("lib.dylib");
        std::fs::write(&grammar, "").unwrap();

        let err = mock
            .attach_grammar(&reg(
                &grammar,
                &AbsolutePath::rooted("/no/such/highlights.scm"),
            ))
            .expect_err("missing highlights path must be rejected");
        assert!(
            err.contains("highlights.scm read failed"),
            "unexpected message: {err}"
        );
    }

    #[test]
    fn attach_grammar_succeeds_when_both_paths_exist() {
        let mut mock = MockHost::new();
        let dir = tempfile::tempdir().unwrap();
        let grammar = dir.path().join("lib.dylib");
        let highlights = dir.path().join("highlights.scm");
        std::fs::write(&grammar, "").unwrap();
        std::fs::write(&highlights, "").unwrap();

        mock.attach_grammar(&reg(&grammar, &highlights))
            .expect("both paths existing must succeed");
        assert!(mock.has_grammar("rust"));
    }
}
